use super::*;
use ael_ast::RepoPath;
use ael_ast::core::{
    CoreBuildUnit, ModelLoad, NameCandidate, ProjectModel, ProjectModelId, UnitInclusion,
};
use ael_ast::project_model::{LoadInput, ManifestPattern, ManifestStatus};

pub(crate) const GOMOD_MODEL_ID: ProjectModelId = ProjectModelId::new("gomod");

pub(crate) struct GoModModel;

#[derive(Default, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct GoData {
    name: Option<String>,
    pub(crate) go_modules: BTreeMap<String, GoManifest>,
    pub(crate) go_workspaces: BTreeMap<String, GoWork>,
}

fn infer_name_from_go_mod(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line
            .trim()
            .strip_prefix("module")?
            .strip_prefix(char::is_whitespace)?;
        let raw = rest.split("//").next()?.trim();
        // Project naming is best effort, even for an otherwise rejected manifest.
        let path = ['"', '`']
            .into_iter()
            .find_map(|q| raw.strip_prefix(q)?.strip_suffix(q))
            .unwrap_or(raw)
            .trim()
            .trim_end_matches('/');
        let mut parts = path.rsplit('/');
        let last = parts.next()?;
        let version = last
            .strip_prefix('v')
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
        let name = if version {
            parts.next().unwrap_or(last)
        } else {
            last
        };
        (!name.is_empty()).then(|| name.to_owned())
    })
}

impl GoData {
    fn read(&mut self, path: &RepoPath, source: Result<&str, String>) -> Result<(), String> {
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        if path.as_str() == "go.mod" {
            self.name = source.as_deref().ok().and_then(infer_name_from_go_mod);
        }
        if name == "go.mod" {
            let module = self.go_modules.entry(dir.into()).or_default();
            *module = GoManifest::parse(source?)?;
        } else {
            let workspace = self.go_workspaces.entry(dir.into()).or_default();
            *workspace = GoWork::parse(source?)?;
        }
        Ok(())
    }
}

impl ProjectModel for GoModModel {
    type Loaded = GoData;
    fn id(&self) -> ProjectModelId {
        GOMOD_MODEL_ID
    }

    fn build_unit_kind(&self) -> &'static str {
        "go"
    }

    fn manifests(&self) -> &'static [ManifestPattern] {
        &[
            ManifestPattern::Exact("go.mod"),
            ManifestPattern::Exact("go.work"),
        ]
    }

    fn load(&self, input: &LoadInput<'_>) -> ModelLoad<Self::Loaded> {
        let mut out = ModelLoad::<Self::Loaded>::default();
        for (path, bytes) in input.manifests {
            let parsed = RepoPath::parse(path)
                .map_err(|e| e.to_string())
                .and_then(|_| {
                    let source =
                        std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
                            .map_err(|e| e.to_string());
                    out.data.read(path, source)
                });
            match parsed {
                Ok(()) => {
                    out.statuses.insert(path.clone(), ManifestStatus::Parsed);
                }
                Err(reason) => out.reject(path.clone(), reason),
            }
        }
        out
    }

    fn fingerprint(&self, loaded: &ModelLoad<Self::Loaded>) -> [u8; 32] {
        ael_ast::StableDigest::serde(&(&loaded.data, &loaded.statuses))
    }

    fn build_units(&self, loaded: &ModelLoad<Self::Loaded>) -> Vec<CoreBuildUnit> {
        loaded
            .data
            .go_modules
            .iter()
            .map(|(dir, item)| CoreBuildUnit {
                kind: self.build_unit_kind(),
                root: RepoPath::new(dir),
                name: item.module.clone(),
                exports: vec![],
                complete: !loaded.issues.iter().any(|issue| {
                    ael_ast::model::valid_file_path(&issue.path)
                        && ael_ast::paths::dir_of(&issue.path) == dir
                }),
                inclusion: if dir.is_empty() {
                    UnitInclusion::Always
                } else {
                    UnitInclusion::NeedsProductionSources
                },
            })
            .collect()
    }

    fn project_name(&self, loaded: &ModelLoad<Self::Loaded>) -> Option<NameCandidate> {
        Some(NameCandidate {
            priority: 30,
            name: loaded.data.name.clone()?,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct GoWork {
    uses: Vec<String>,
    pub(super) replacements: BTreeMap<String, BTreeMap<String, Replacement>>,
}

impl GoWork {
    /// A workspace governs only modules that appear in its use list.
    pub(crate) fn members_for(&self, work_dir: &str, module_root: &str) -> Vec<String> {
        let mut members: Vec<_> = self
            .uses
            .iter()
            .filter_map(|dir| normalize_rel_path(work_dir, dir))
            .collect();
        if !members.iter().any(|dir| dir == module_root) {
            members.clear();
        }
        members
    }

    pub(crate) fn parse(source: &str) -> Result<Self, String> {
        let mut work = Self::default();
        let mut block = None;
        for line in source.lines() {
            let (words, _) = manifest_words(line)?;
            let (directive, args) = match words.as_slice() {
                [")"] => {
                    block
                        .take()
                        .ok_or("unexpected closing parenthesis in go.work")?;
                    continue;
                }
                [_, "(", ")"] if block.is_none() => continue,
                [directive, "(", args @ .., ")"] if block.is_none() => (*directive, args),
                [directive, "("] if block.is_none() => {
                    block = Some(*directive);
                    continue;
                }
                [] => continue,
                [directive, args @ ..] => {
                    block.map_or((*directive, args), |block| (block, words.as_slice()))
                }
            };
            if directive == "replace" {
                let parsed =
                    GoManifest::parse(&format!("module workspace\nreplace {}\n", args.join(" ")))?;
                for (module, entries) in parsed.replacements {
                    work.replacements.entry(module).or_default().extend(entries);
                }
            } else if directive == "use" {
                let [dir] = args else {
                    return Err("expected one directory per go.work use entry".into());
                };
                let dir = unquote_go_string(dir)
                    .filter(|value| !value.is_empty() && !matches!(*dir, "(" | ")"))
                    .ok_or("invalid go.work use directory")?;
                work.uses.push(dir.into_owned());
            }
        }
        if let Some(name) = block {
            return Err(format!("unclosed {name} block in go.work"));
        }
        Ok(work)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct GoManifest {
    pub(super) module: Option<String>,
    requires: BTreeMap<String, String>,
    pub(super) replacements: BTreeMap<String, BTreeMap<String, Replacement>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(super) enum Replacement {
    Local(String),
    External { path: String, version: String },
}

impl Replacement {
    pub(super) fn local_root(
        &self,
        module_root: &str,
        workspace_root: Option<&Path>,
    ) -> Option<String> {
        let Self::Local(path) = self else {
            return None;
        };
        let target = Path::new(path);
        if target.is_absolute() {
            let target = normalize_absolute_path(target);
            let checkout = normalize_absolute_path(workspace_root?);
            let relative = target.strip_prefix(checkout).ok()?;
            return relative.to_str().map(str::to_owned);
        }
        normalize_rel_path(module_root, path)
    }
}

fn normalize_absolute_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if normalized.file_name().is_some() {
                    normalized.pop();
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

impl GoManifest {
    pub(crate) fn parse(source: &str) -> Result<Self, String> {
        use std::str::FromStr;
        let text = go_mod_source(source)?;
        let parsed = gomod_parser::GoMod::from_str(&text)?;
        if parsed.module.is_empty() {
            return Err("missing module path".into());
        }
        let mut manifest = Self {
            module: Some(parsed.module),
            requires: parsed
                .require
                .into_iter()
                .map(|dep| (dep.module.module_path, dep.module.version))
                .collect(),
            replacements: BTreeMap::new(),
        };
        for entry in parsed.replace {
            let replacement = match entry.replacement {
                gomod_parser::Replacement::FilePath(path) => {
                    if !Path::new(&path).is_absolute()
                        && !matches!(path.as_str(), "." | "..")
                        && !path.starts_with("./")
                        && !path.starts_with("../")
                    {
                        return Err(format!(
                            "replacement {path} needs a version or a directory path"
                        ));
                    }
                    Replacement::Local(path)
                }
                gomod_parser::Replacement::Module(module) => Replacement::External {
                    path: module.module_path,
                    version: module.version,
                },
            };
            manifest
                .replacements
                .entry(entry.module_path)
                .or_default()
                .insert(entry.version.unwrap_or_default(), replacement);
        }
        Ok(manifest)
    }

    pub(super) fn replacement_for<'a, 'b>(
        &self,
        import: &'a str,
        replacements: &'b BTreeMap<String, BTreeMap<String, Replacement>>,
    ) -> Option<(&'b Replacement, &'a str)> {
        std::iter::once(import)
            .chain(import.rmatch_indices('/').map(|(end, _)| &import[..end]))
            .find_map(|module| {
                let replacements = replacements.get(module)?;
                let replacement = self
                    .requires
                    .get(module)
                    .and_then(|version| replacements.get(version))
                    .or_else(|| replacements.get(""))?;
                Some((replacement, package_suffix(import, module)?))
            })
    }
}

pub(super) fn package_suffix<'a>(import: &'a str, module: &str) -> Option<&'a str> {
    let suffix = import.strip_prefix(module)?;
    if suffix.is_empty() {
        Some(suffix)
    } else {
        suffix.strip_prefix('/').filter(|path| valid_go_path(path))
    }
}

// gomod-parser 0.6.1 consumes trailing comments as replacement versions,
// requires whitespace after a version at EOF and drops numeric escape prefixes.

fn go_mod_source(source: &str) -> Result<Cow<'_, str>, String> {
    if source.ends_with('\n') && !source.contains(['"', '`']) && !source.contains("//") {
        return Ok(Cow::Borrowed(source));
    }
    let mut cleaned = String::with_capacity(source.len() + 1);
    for line in source.lines() {
        if line.contains(['"', '`']) {
            let (words, _) = manifest_words(line)?;
            for (index, word) in words.iter().enumerate() {
                if index > 0 {
                    cleaned.push(' ');
                }
                if word.starts_with('\u{60}') || (word.starts_with('"') && word.contains('\\')) {
                    let value = unquote_go_string(word).ok_or("invalid go.mod escape")?;
                    if value.chars().any(char::is_control) {
                        return Err("control character in go.mod path".into());
                    }
                    cleaned.push_str(&serde_json::to_string(&value).expect("serializable path"));
                } else {
                    cleaned.push_str(word);
                }
            }
        } else if line.contains("=>") && line.contains("//") {
            let (_, comment) = manifest_words(line)?;
            cleaned.push_str(line.strip_suffix(comment).unwrap().trim_end());
        } else {
            cleaned.push_str(line);
        }
        cleaned.push('\n');
    }
    Ok(Cow::Owned(cleaned))
}

/// Split manifest words while keeping quoted paths intact and recognizing only unquoted comments.
fn manifest_words(mut line: &str) -> Result<(Vec<&str>, &str), String> {
    let mut words = Vec::new();
    loop {
        line = line.trim_start();
        if line.is_empty() || line.starts_with("//") {
            return Ok((words, line));
        }
        let end = if line.starts_with(['(', ')']) {
            1
        } else if let Some(raw) = line.strip_prefix('`') {
            raw.find('`').ok_or("unterminated raw string")? + 2
        } else if let Some(quoted) = line.strip_prefix('"') {
            let mut escaped = false;
            let Some(end) = quoted.char_indices().find_map(|(i, ch)| {
                let closes = ch == '"' && !escaped;
                escaped = ch == '\\' && !escaped;
                closes.then_some(i + 2)
            }) else {
                return Err("unterminated quoted string".into());
            };
            end
        } else {
            let code = line.split_once("//").map_or(line, |(code, _)| code);
            code.find(|ch: char| ch.is_whitespace() || matches!(ch, '(' | ')'))
                .unwrap_or(code.len())
        };
        let (word, rest) = line.split_at(end);
        words.push(word);
        line = rest;
    }
}

#[test]
fn module_names_strip_only_numeric_version_segments() {
    let mut models = ael_ast::core::ProjectModels::default();
    models.register(GoModModel);
    let enabled = [GOMOD_MODEL_ID].into();
    for (suffix, expected) in [
        ("v1", "kv"),
        ("v18446744073709551616", "kv"),
        ("v", "v"),
        ("v3beta", "v3beta"),
    ] {
        models.insert_manifest(
            &enabled,
            RepoPath::new("go.mod"),
            format!("module example.org/kv/{suffix}\n")
                .into_bytes()
                .into(),
        );
        assert_eq!(models.project_name(&enabled).as_deref(), Some(expected));
    }
}
