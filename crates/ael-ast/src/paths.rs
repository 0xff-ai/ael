//! Path normalization, compiled glob sets, glob matching/escaping, and source-scope helpers.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

/// Directory names always excluded from repository walking and indexing.
///
/// Kept global (including common ecosystem build/vendor folders) so directory walking prunes large
/// trees even when the corresponding language pack is disabled. `.pi` holds pi agent configuration,
/// such as the AEL pi extension from `@0xff-ai/pi-ael`.
pub const EXCLUDED_DIRS: &[&str] = &[
    ".ael",
    ".git",
    ".pi",
    "target",
    "node_modules",
    "vendor",
    ".venv",
    "venv",
    "__pycache__",
];

/// Normalize a repo-relative path to forward slashes without leading `./` or `/`.
pub fn normalize_repo_path(raw: &str) -> Cow<'_, str> {
    if raw.contains('\\') {
        Cow::Owned(trim_leading_rel(&raw.replace('\\', "/")).to_owned())
    } else {
        Cow::Borrowed(trim_leading_rel(raw))
    }
}

fn trim_leading_rel(mut s: &str) -> &str {
    while let Some(rest) = s.strip_prefix("./").or_else(|| s.strip_prefix('/')) {
        s = rest;
    }
    s
}

/// Return the repository-relative directory of `file`, or `"."` for root-level files.
pub fn dir_of(file: &str) -> &str {
    trim_leading_rel(file)
        .rsplit_once('/')
        .map_or(".", |(dir, _)| dir)
}

/// Normalize a relative path against a repo-relative `base_dir` (use `"."` for repo root).
///
/// Returns `None` if a `..` segment would pop past the repository root.
pub fn normalize_rel_path(base_dir: &str, rel: &str) -> Option<String> {
    use typed_path::Utf8UnixPath;
    // Check the whole relative expression so parents can consume base components.
    let joined = Utf8UnixPath::new(base_dir).join(rel);
    Some(
        Utf8UnixPath::new("")
            .join_checked(joined)
            .ok()?
            .normalize()
            .into_string(),
    )
}

#[derive(Debug, Clone)]
pub struct CompiledGlobSet {
    literals: Vec<String>,
    identity: [u8; 32],
    sets: Vec<GlobSet>,
}

impl Default for CompiledGlobSet {
    fn default() -> Self {
        Self::compile(&[])
    }
}

impl PartialEq for CompiledGlobSet {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
    }
}

impl Eq for CompiledGlobSet {}

impl CompiledGlobSet {
    pub fn compile(patterns: &[String]) -> Self {
        Self::compile_with(true, patterns)
    }

    pub fn compile_with(literal_separator: bool, patterns: &[String]) -> Self {
        let mut literals = Vec::new();
        let mut globs = Vec::new();
        let mut digest = crate::StableDigest::default();
        digest.field(&[literal_separator as u8]);
        for raw in patterns {
            let norm = normalize_repo_path(raw);
            digest.field(norm.as_bytes());
            match GlobBuilder::new(&norm)
                .literal_separator(literal_separator)
                .build()
            {
                Ok(glob) => globs.push(glob),
                Err(_) => literals.push(norm.into_owned()),
            }
        }
        // A combined regex can exceed the compiler's size limit even when
        // every individual glob parses. Isolate only the failing group.
        let mut sets = Vec::new();
        let mut pending = vec![globs.as_slice()];
        while let Some(group) = pending.pop() {
            let mut builder = GlobSetBuilder::new();
            for glob in group {
                builder.add(glob.clone());
            }
            match builder.build() {
                Ok(set) => sets.push(set),
                Err(_) if group.len() == 1 => literals.push(group[0].glob().to_owned()),
                Err(_) => {
                    let (left, right) = group.split_at(group.len() / 2);
                    pending.extend([left, right]);
                }
            }
        }
        Self {
            identity: digest.finish(),
            literals,
            sets,
        }
    }

    pub fn is_match(&self, file: &str) -> bool {
        let norm = normalize_repo_path(file);
        self.literals.iter().any(|lit| lit == norm.as_ref())
            || self.sets.iter().any(|set| set.is_match(norm.as_ref()))
    }
}

pub fn glob_matches(pattern: &str, file: &str) -> bool {
    let pat = normalize_repo_path(pattern);
    let file = normalize_repo_path(file);
    GlobBuilder::new(&pat)
        .literal_separator(true)
        .build()
        .map_or_else(
            |_| pat.as_ref() == file.as_ref(),
            |g| g.compile_matcher().is_match(file.as_ref()),
        )
}

pub fn glob_specificity(pattern: &str) -> usize {
    let pat = normalize_repo_path(pattern);
    let literal_prefix = pat.find(['*', '?', '[', '{']).unwrap_or(pat.len());
    literal_prefix * 1024 + pat.len()
}

/// Escape glob metacharacters (`*`, `?`, `[`, `]`, `{`, `}`, `\`) in a literal path so it matches
/// only itself.
pub fn escape_glob_path(path: &str) -> String {
    let mut escaped = String::with_capacity(path.len());
    for ch in path.chars() {
        match ch {
            '*' | '?' | '[' | ']' | '{' | '}' => {
                escaped.push('[');
                escaped.push(ch);
                escaped.push(']');
            }
            '\\' => escaped.push('/'),
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// Whether `file` lies outside every [`EXCLUDED_DIRS`] directory. Every repository file listing
/// (`repo_files`) applies this, whether or not the file has a language adapter.
pub fn in_repo_scope(file: &str) -> bool {
    !file.split('/').any(|part| EXCLUDED_DIRS.contains(&part))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IgnoreFilter {
    patterns: Vec<String>,
    compiled: CompiledGlobSet,
}

impl IgnoreFilter {
    pub fn new(patterns: impl IntoIterator<Item = String>) -> Self {
        let patterns: Vec<String> = patterns.into_iter().collect();
        let compiled = CompiledGlobSet::compile(&patterns);
        Self { patterns, compiled }
    }

    pub fn patterns(&self) -> &[String] {
        &self.patterns
    }

    pub fn is_ignored(&self, file: &str) -> bool {
        self.compiled.is_match(file)
    }
}

/// `repo_root` relative to the Git `workdir`, as a forward-slash prefix: empty at the worktree
/// root, and `None` when `repo_root` is not inside `workdir`.
pub fn workdir_prefix(repo_root: &Path, workdir: &Path) -> Option<String> {
    let rel = if let (Ok(canon_root), Ok(canon_wd)) = (
        std::fs::canonicalize(repo_root),
        std::fs::canonicalize(workdir),
    ) {
        canon_root.strip_prefix(&canon_wd).ok()?.to_path_buf()
    } else {
        repo_root.strip_prefix(workdir).ok()?.to_path_buf()
    };
    let rel_str = rel.to_str()?;
    Some(normalize_repo_path(rel_str).into_owned())
}

/// Strip a workdir-relative directory prefix at a path boundary. An empty prefix denotes the root.
pub fn strip_repo_prefix<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        Some(path)
    } else {
        path.strip_prefix(prefix)?.strip_prefix('/')
    }
}

/// Strict ancestor directories of `path`, nearest first, ending with repository root `""`.
///
/// For a file path (e.g. `"a/b/c.rs"`), this yields `"a/b"`, `"a"`, `""`.
/// For a directory path (e.g. `"a/b"`), it skips `"a/b"` itself and yields `"a"`, `""`.
pub fn enclosing_dirs(path: &str) -> impl DoubleEndedIterator<Item = &str> {
    std::iter::once("")
        .chain(path.match_indices('/').map(|(i, _)| &path[..i]))
        .rev()
}

/// Nearest entry in `by_dir` at a strict ancestor directory of `path`, returning `(dir, &value)`.
pub fn nearest_ancestor<'a, T>(
    by_dir: &'a BTreeMap<String, T>,
    path: &str,
) -> Option<(&'a str, &'a T)> {
    enclosing_dirs(path)
        .find_map(|dir| by_dir.get_key_value(dir))
        .map(|(dir, value)| (dir.as_str(), value))
}

/// Segment-boundary slash prefix match (`"pkg/sub"` matches `"pkg"` and `"pkg/"`, not `"pkg2"`).
pub fn slash_prefix_matches(specifier: &str, declared: &str) -> bool {
    specifier
        .strip_prefix(declared.trim_end_matches('/'))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// True when any parent directory segment of normalized `path` matches an entry in `dirs`.
pub fn has_dir_segment(path: &str, dirs: &[&str]) -> bool {
    path.rsplit('/').skip(1).any(|dir| dirs.contains(&dir))
}

/// Strip a leading UTF-8 byte order mark when present.
#[must_use]
pub fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)
}

/// Build a literal-separator [`GlobSet`] from workspace member patterns.
pub fn workspace_globs<'a>(patterns: impl IntoIterator<Item = &'a str>) -> Result<GlobSet, String> {
    let mut builder = GlobSetBuilder::new();
    for raw in patterns {
        let pattern = raw.trim().trim_start_matches("./").trim_end_matches('/');
        builder.add(
            GlobBuilder::new(pattern)
                .literal_separator(true)
                .build()
                .map_err(|e| e.to_string())?,
        );
    }
    builder.build().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_paths_and_globs() {
        let patterns = ["src/*.rs", "pkg/**", "[unclosed"].map(String::from);
        let filter = IgnoreFilter::new(patterns.clone());
        assert_eq!(filter.patterns(), patterns);
        assert_eq!(filter, IgnoreFilter::new(patterns.clone()));
        assert_ne!(filter, IgnoreFilter::default());
        let matches = ["./src\\a.rs", "src/.a.rs", "pkg/a/b", "[unclosed"];
        let misses = ["other", "SRC/a.rs", "src/a/b.rs", "pkg2/a"];
        for path in matches.into_iter().chain(misses) {
            let expected = matches.contains(&path);
            assert_eq!(patterns.iter().any(|p| glob_matches(p, path)), expected);
            assert_eq!(filter.is_ignored(path), expected);
            assert!(!IgnoreFilter::default().is_ignored(path));
        }
        for (literal, other) in [("[id]", "i"), ("{a,b}", "a"), ("a*b?c", "axbyc")] {
            let pattern = format!("{}/**", escape_glob_path(literal));
            assert!(glob_matches(&pattern, &format!("{literal}/file")));
            assert!(!glob_matches(&pattern, &format!("{other}/file")));
        }
        assert!(glob_matches(&escape_glob_path(r"a\b"), "a/b"));

        assert_eq!(normalize_rel_path("a", "../b").as_deref(), Some("b"));
        assert_eq!(normalize_rel_path("src", "..").as_deref(), Some(""));
        assert_eq!(normalize_rel_path("src", "../../escape"), None);
        let patterns = ["src/*", "src/**", "src/routes/**", "src/routes/[[]id[]]/**"];
        let scores = patterns.map(glob_specificity);
        assert!(scores.is_sorted_by(|left, right| left < right));

        for dir in EXCLUDED_DIRS {
            assert!(!in_repo_scope(&format!("{dir}/file.py")), "{dir}");
            assert!(!in_repo_scope(&format!("nested/{dir}/file.py")), "{dir}");
        }
        assert!(in_repo_scope("src/venv.py"));
    }
}
