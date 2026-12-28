//! Hermetic, in-process `gix`-backed repository fixtures shared across AEL test suites.
//!
//! Avoids developer `~/.gitconfig` interference (`commit.gpgsign`, `status.showUntrackedFiles`,
//! `core.autocrlf`) and eliminates duplicated `run_git` / `init_git_repo` preambles across crates.
//! [`AelCommand`] runs the `ael` binary with the same isolation.

mod cli;
mod git;
pub use cli::{AelCommand, CliOutput, DaemonGuard};
pub use git::git_cmd;
use serde_json::Value;
pub mod middleware;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

pub const KCL_IMPORTS: &str = "import ael\nimport ael.impl\nimport ael.ref";
pub const KCL_CHANGE_IMPORTS: &str = "import ael.change\nimport ael.ref";

/// Prefix a spec body with the `ael`, `ael.impl`, and `ael.ref` imports every fixture needs.
#[must_use]
pub fn kcl(body: &str) -> String {
    format!("{KCL_IMPORTS}\n\n{body}")
}

/// Prefix a `change.Change` body with the `ael.change` and `ael.ref` imports.
#[must_use]
pub fn kcl_change(body: &str) -> String {
    format!("{KCL_CHANGE_IMPORTS}\n\n{body}")
}

/// The path of `$name` under the calling crate's `tests/fixtures/`.
///
/// This is a macro because `CARGO_MANIFEST_DIR` must expand in the calling crate. Pass a scenario
/// directory to [`TestRepo::copy_dir`]; never compile or index-and-edit it in place.
#[macro_export]
macro_rules! fixture {
    ($name:expr) => {
        ::std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join($name)
    };
}

/// Contents of the calling crate's `tests/fixtures/<rel>` as a `&'static str`.
///
/// Embeds the file at compile time, so a missing or non-UTF-8 fixture is a build error. Use it
/// where a test needs source text rather than a repository; `$rel` must be a string literal.
#[macro_export]
macro_rules! fixture_str {
    ($rel:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/",
            $rel
        ))
    };
}

/// `(path, contents)` pairs for `files` under the calling crate's `tests/fixtures/<dir>/`.
///
/// Each path is relative to `dir`, so the array feeds an in-memory index laid out like the
/// directory. Contents are embedded as by [`fixture_str!`]; arguments must be string literals.
#[macro_export]
macro_rules! fixture_files {
    ($dir:literal, [$($file:literal),+ $(,)?]) => {
        [$((
            $file,
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/",
                $dir,
                "/",
                $file
            )),
        )),+]
    };
}

/// The `.ael/` directory of the spec-only fixture `name` under `fixtures/specs/`.
///
/// Compiling writes `.gen/` next to the sources, so copy the directory before compiling it.
#[must_use]
pub fn fixture_spec_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/specs")
        .join(name)
        .join(".ael")
}

/// Hermetic temporary Git + `.ael/` repository fixture.
pub struct TestRepo {
    /// Owns the temporary directory and removes it on drop.
    _dir: TempDir,
    /// The directory's resolved path. On macOS the default temp folder is under `/var`, a link
    /// to `/private/var`, and `ael` reports resolved paths.
    root: PathBuf,
    commit_seq: i64,
}

impl AsRef<Path> for TestRepo {
    fn as_ref(&self) -> &Path {
        &self.root
    }
}

impl TestRepo {
    /// Create a bare temporary directory without Git initialization.
    ///
    /// # Panics
    /// Panics if temporary directory creation fails.
    #[must_use]
    pub fn non_git() -> Self {
        let dir = TempDir::new().expect("create temp non-git dir");
        Self {
            root: dir
                .path()
                .canonicalize()
                .expect("resolve temp test repo dir"),
            _dir: dir,
            commit_seq: 1_700_000_000,
        }
    }

    /// Root path of the temporary repository on disk.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Join a relative path against the repository root.
    #[must_use]
    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    /// Write raw bytes to a repository-relative path, creating parent directories as needed.
    ///
    /// # Panics
    /// Panics on filesystem errors.
    pub fn write_bytes(&self, rel: &str, bytes: &[u8]) -> &Self {
        let dest = self.root.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(&dest, bytes).expect("write fixture file");
        self
    }

    /// Write UTF-8 text to a repository-relative path, creating parent directories as needed.
    pub fn write(&self, rel: &str, content: &str) -> &Self {
        self.write_bytes(rel, content.as_bytes())
    }

    /// Recursively copy all files from `src` into this repository's root, creating parent dirs.
    pub fn copy_dir(&self, src: impl AsRef<Path>) -> &Self {
        let src = src.as_ref();
        let mut stack = vec![src.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).expect("read fixture dir") {
                let entry = entry.expect("read fixture dir entry");
                let path = entry.path();
                let kind = entry.file_type().expect("read fixture entry type");
                if kind.is_dir() {
                    stack.push(path);
                } else if kind.is_file() {
                    let rel = path.strip_prefix(src).expect("strip fixture root");
                    let dest = self.root.join(rel);
                    if let Some(parent) = dest.parent() {
                        fs::create_dir_all(parent).expect("create parent dirs");
                    }
                    fs::copy(&path, &dest).expect("copy fixture file");
                }
            }
        }
        self
    }

    /// Write a `.ael/<rel>` specification file.
    pub fn spec(&self, rel: &str, content: &str) -> &Self {
        self.write(&format!(".ael/{rel}"), content)
    }

    /// Write a minimal `.ael/kcl.mod` (and `.ael/.gitignore`) configured with optional packs.
    pub fn with_kcl_mod(&self, package_name: &str, packs: &[&str]) -> &Self {
        let mut manifest = format!(
            "[package]\nname = \"{package_name}\"\nedition = \"v0.13.3\"\nversion = \"0.1.0\"\n\n[dependencies]\nael = {{ path = \".gen/ael\" }}\npacks = {{ path = \".gen/packs\" }}\n"
        );
        if !packs.is_empty() {
            let quoted: Vec<String> = packs.iter().map(|p| format!("\"{p}\"")).collect();
            manifest.push_str(&format!("\n[ael]\npacks = [{}]\n", quoted.join(", ")));
        }
        self.spec("kcl.mod", &manifest);
        self.spec(".gitignore", ".gen/\n");
        self
    }

    /// Remove a file from the working tree (ignoring missing files).
    pub fn remove(&self, rel: &str) -> &Self {
        let _ = fs::remove_file(self.root.join(rel));
        self
    }
}

/// Validate the structural Draft 2020-12 keywords emitted for Workbench reports,
/// including `allOf`, `anyOf`, `oneOf` alongside outer object keywords, and
/// `unevaluatedProperties: false`.
pub fn matches_schema(document: &Value, schema: &Value, wire: &Value) -> bool {
    validate_schema(document, schema, wire).is_some()
}

fn validate_schema<'w>(
    document: &Value,
    schema: &Value,
    wire: &'w Value,
) -> Option<BTreeSet<&'w str>> {
    if let Some(accept) = schema.as_bool() {
        return accept.then(BTreeSet::new);
    }

    let mut evaluated = BTreeSet::new();

    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        let target = document
            .pointer(reference.strip_prefix('#').expect("local ref"))
            .expect("resolved ref");
        evaluated.extend(validate_schema(document, target, wire)?);
    }
    if let Some(all) = schema.get("allOf").and_then(Value::as_array) {
        for sub in all {
            evaluated.extend(validate_schema(document, sub, wire)?);
        }
    }
    if let Some(options) = schema.get("anyOf").and_then(Value::as_array) {
        let mut any_matched = false;
        for opt in options {
            if let Some(ev) = validate_schema(document, opt, wire) {
                any_matched = true;
                evaluated.extend(ev);
            }
        }
        if !any_matched {
            return None;
        }
    }
    if let Some(options) = schema.get("oneOf").and_then(Value::as_array) {
        let mut matches = options
            .iter()
            .filter_map(|opt| validate_schema(document, opt, wire));
        let single = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        evaluated.extend(single);
    }
    if let Some(constant) = schema.get("const")
        && constant != wire
    {
        return None;
    }
    if let Some(values) = schema.get("enum").and_then(Value::as_array)
        && !values.contains(wire)
    {
        return None;
    }
    if let Some(kind_val) = schema.get("type") {
        let ok = match kind_val {
            Value::Array(types) => types
                .iter()
                .any(|k| primitive_type_matches(k.as_str().expect("type string"), wire)),
            Value::String(k) => primitive_type_matches(k, wire),
            other => panic!("unexpected schema type {other}"),
        };
        if !ok {
            return None;
        }
    }

    if let Some(items) = wire.as_array() {
        if let Some(min) = schema.get("minItems").and_then(Value::as_u64)
            && (items.len() as u64) < min
        {
            return None;
        }
        if let Some(max) = schema.get("maxItems").and_then(Value::as_u64)
            && (items.len() as u64) > max
        {
            return None;
        }
        let prefix_len = if let Some(prefix) = schema.get("prefixItems").and_then(Value::as_array) {
            for (sub, item) in prefix.iter().zip(items.iter()) {
                validate_schema(document, sub, item)?;
            }
            prefix.len()
        } else {
            0
        };
        if let Some(item_schema) = schema.get("items") {
            for item in items.iter().skip(prefix_len) {
                validate_schema(document, item_schema, item)?;
            }
        }
    }

    if let Some(object) = wire.as_object() {
        if let Some(required) = schema.get("required").and_then(Value::as_array)
            && !required
                .iter()
                .all(|field| object.contains_key(field.as_str().expect("field name")))
        {
            return None;
        }
        let props = schema.get("properties").and_then(Value::as_object);
        let additional = schema.get("additionalProperties");
        for (field, value) in object {
            if let Some(prop) = props.and_then(|p| p.get(field)) {
                validate_schema(document, prop, value)?;
                evaluated.insert(field.as_str());
            } else if let Some(additional) = additional {
                validate_schema(document, additional, value)?;
                evaluated.insert(field.as_str());
            }
        }
        if let Some(uneval) = schema.get("unevaluatedProperties") {
            for (field, value) in object {
                if !evaluated.contains(field.as_str()) {
                    validate_schema(document, uneval, value)?;
                    evaluated.insert(field.as_str());
                }
            }
        }
    }

    Some(evaluated)
}

fn primitive_type_matches(kind: &str, wire: &Value) -> bool {
    match kind {
        "object" => wire.is_object(),
        "array" => wire.is_array(),
        "string" => wire.is_string(),
        "boolean" => wire.is_boolean(),
        "null" => wire.is_null(),
        "integer" => wire.is_i64() || wire.is_u64(),
        "number" => wire.is_number(),
        other => panic!("unexpected schema type {other}"),
    }
}

#[cfg(test)]
mod schema_tests {
    use super::matches_schema;
    use serde_json::json;

    #[test]
    fn enforces_outer_required_and_unevaluated_properties_on_composite_objects() {
        let one_of_schema = json!({
            "type": "object",
            "required": ["strict"],
            "properties": {
                "strict": { "type": "boolean" }
            },
            "oneOf": [
                {
                    "type": "object",
                    "required": ["status", "result"],
                    "properties": {
                        "status": { "const": "ok" },
                        "result": { "type": "string" }
                    }
                },
                {
                    "type": "object",
                    "required": ["status"],
                    "properties": {
                        "status": { "const": "skipped" }
                    }
                }
            ],
            "unevaluatedProperties": false
        });
        assert!(matches_schema(
            &one_of_schema,
            &one_of_schema,
            &json!({"strict": true, "status": "ok", "result": "done"})
        ));
        assert!(
            !matches_schema(
                &one_of_schema,
                &one_of_schema,
                &json!({"status": "skipped"})
            ),
            "missing outer required field must fail"
        );
        assert!(
            !matches_schema(
                &one_of_schema,
                &one_of_schema,
                &json!({"strict": true, "status": "skipped", "extra": 1})
            ),
            "unevaluated extra field on oneOf composite must fail"
        );

        let all_of_schema = json!({
            "$defs": {
                "Inner": {
                    "type": "object",
                    "required": ["a"],
                    "properties": { "a": { "type": "integer" } }
                }
            },
            "type": "object",
            "allOf": [{ "$ref": "#/$defs/Inner" }],
            "required": ["b"],
            "properties": { "b": { "type": "string" } },
            "unevaluatedProperties": false
        });
        assert!(matches_schema(
            &all_of_schema,
            &all_of_schema,
            &json!({"a": 1, "b": "x"})
        ));
        assert!(!matches_schema(
            &all_of_schema,
            &all_of_schema,
            &json!({"a": 1, "b": "x", "rogue": true})
        ));
    }
}
