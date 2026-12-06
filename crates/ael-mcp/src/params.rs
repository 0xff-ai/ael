//! Typed MCP tool parameter structs with automatic JSON Schema generation via `schemars`.

use ael_engine::{
    CheckOptions, DEFAULT_HISTORY_COMMIT_LIMIT, DiffTarget, EngineError, EngineResult, GitRev,
};
use ael_model::EntityKind;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};

/// Output format: `markdown` or `json`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    /// Readable Markdown.
    #[default]
    Markdown,
    /// Pretty-printed JSON.
    Json,
}

fn de_null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn default_json_format() -> OutputFormat {
    OutputFormat::Json
}

fn de_null_json_format<'de, D>(deserializer: D) -> std::result::Result<OutputFormat, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<OutputFormat>::deserialize(deserializer)?.unwrap_or(OutputFormat::Json))
}

fn default_commit_limit() -> usize {
    DEFAULT_HISTORY_COMMIT_LIMIT
}

/// Validated execution mode for `ael_inspect`.
#[derive(Debug, Clone)]
pub enum InspectAction {
    /// List entities matching a specific [`EntityKind`] (`ShowQuery::ByKind`).
    ByKind(EntityKind),
    /// Build the token-budgeted context of the target entities (`Engine::context`).
    Context(Vec<String>),
}

/// Parameters for `ael_inspect`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectParams {
    /// Entity keys (`component.storage`), ids, aliases, or search text.
    #[serde(default, deserialize_with = "de_null_default")]
    pub targets: Vec<String>,
    /// List every entity of one kind instead. Exclusive with `targets`.
    #[serde(default)]
    pub kind: Option<String>,
    /// `"markdown"` (default) or `"json"`.
    #[serde(default, deserialize_with = "de_null_default")]
    pub format: OutputFormat,
}

impl TryFrom<InspectParams> for (InspectAction, OutputFormat) {
    type Error = EngineError;

    fn try_from(params: InspectParams) -> EngineResult<Self> {
        let format = params.format;
        let targets: Vec<String> = params
            .targets
            .into_iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();

        match (params.kind, targets.is_empty()) {
            (Some(_), false) => Err(EngineError::InvalidInput(
                "`ael_inspect`: `kind` cannot be combined with `targets`".to_string(),
            )),
            (Some(kind), true) => {
                let kind: EntityKind = kind
                    .trim()
                    .parse()
                    .map_err(|err| EngineError::InvalidInput(format!("{err}")))?;
                Ok((InspectAction::ByKind(kind), format))
            }
            (None, true) => Err(EngineError::InvalidInput(
                "`ael_inspect`: pass `targets` or `kind`; call `ael_map` for the system map"
                    .to_string(),
            )),
            (None, false) => Ok((InspectAction::Context(targets), format)),
        }
    }
}

/// Parameters for `ael_contract`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContractParams {
    /// Repo-relative paths to existing or prospective files.
    pub paths: Vec<String>,
}

/// Parameters for `ael_history`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HistoryParams {
    /// Entity keys, ids, or aliases.
    pub targets: Vec<String>,
    /// Maximum commits to inspect per target (default 20).
    #[serde(default = "default_commit_limit")]
    pub commits: usize,
}

/// Parameters for `ael_doc`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocParams {
    /// Guide, `schema`, `rules`, `languages`, or schema/rule name. Omit for index.
    #[serde(default, deserialize_with = "de_null_default")]
    pub topics: Vec<String>,
    /// Show full schema tables, examples, and unabridged rule guidance.
    #[serde(default, deserialize_with = "de_null_default")]
    pub full: bool,
    /// `"markdown"` (default) or `"json"`.
    #[serde(default, deserialize_with = "de_null_default")]
    pub format: OutputFormat,
}

/// Parameters for `ael_check`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckParams {
    /// Fail on warnings as well as errors.
    #[serde(default, deserialize_with = "de_null_default")]
    pub strict: bool,
    /// Show diagnostics absent from the base. The full check still determines success.
    #[serde(default)]
    pub only_new: Option<bool>,
    /// Base revision (default: the server's `--base`, or `HEAD`). `.ael/` is read-only when the base contains it.
    #[serde(default)]
    pub base: Option<String>,
    /// `"json"` (default) or `"markdown"`.
    #[serde(
        default = "default_json_format",
        deserialize_with = "de_null_json_format"
    )]
    pub format: OutputFormat,
}

impl Default for CheckParams {
    fn default() -> Self {
        Self {
            strict: false,
            only_new: None,
            base: None,
            format: OutputFormat::Json,
        }
    }
}

impl CheckParams {
    /// Resolve validated [`CheckOptions`]. `yes` accepts a `.ael/` change against the base; the
    /// server sets it only when started with `--architect`.
    ///
    /// # Errors
    /// Returns an error if a supplied `base` is not a valid [`GitRev`].
    pub fn into_options(self, yes: bool) -> EngineResult<CheckOptions> {
        let base = self
            .base
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(GitRev::parse)
            .transpose()?;
        Ok(CheckOptions {
            strict: self.strict,
            base,
            yes,
            only_new: self.only_new.unwrap_or_default(),
            depth: false,
        })
    }
}

/// Parameters for `ael_diff`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiffParams {
    /// Base revision (default: the server's `--base`, or `HEAD`).
    #[serde(default)]
    pub base: Option<String>,
    /// Target revision (omit for the working tree).
    #[serde(default)]
    pub head: Option<String>,
    /// Flag result as error on structural breaks or unwaived blocking drift; `review required` items pass.
    #[serde(default, deserialize_with = "de_null_default")]
    pub fail_on_breaking: bool,
    /// `"markdown"` (default) or `"json"`.
    #[serde(default, deserialize_with = "de_null_default")]
    pub format: OutputFormat,
}

impl DiffParams {
    /// Resolve validated `(base, head_target)` pair.
    ///
    /// # Errors
    /// Returns an error if either revision string fails [`GitRev::parse`].
    pub fn resolve_revs(&self, default_base: &GitRev) -> EngineResult<(GitRev, DiffTarget)> {
        let base = match self
            .base
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => GitRev::parse(raw)?,
            None => default_base.clone(),
        };
        let head = match self
            .head
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => DiffTarget::Revision(GitRev::parse(raw)?),
            None => DiffTarget::Worktree,
        };
        Ok((base, head))
    }
}

/// Parameters for `ael_scan`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScanParams {
    /// List public source symbols and test anchors.
    #[serde(default, deserialize_with = "de_null_default")]
    pub symbols: bool,
    /// Limit the scan to files under this repo-relative prefix.
    #[serde(default)]
    pub path: Option<String>,
    /// With `symbols`, also list visibility-labeled internal declarations (e.g. Rust `pub(crate)`).
    #[serde(default, deserialize_with = "de_null_default")]
    pub internal: bool,
    /// `"markdown"` (default) or `"json"`.
    #[serde(default, deserialize_with = "de_null_default")]
    pub format: OutputFormat,
}

/// Parameters for `ael_write_spec` (`ael mcp --architect` only).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WriteSpecParams {
    /// Path to a `.k` file relative to `.ael/` (e.g. `storage/journal.k`). It must end in `.k`
    /// and stay inside `.ael/`: no `..`, no `.gen` or `.git` part, and no symlinks.
    pub path: String,
    /// Complete KCL file content.
    pub content: String,
}

/// Parameters for `ael_delete_spec` (`ael mcp --architect` only).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteSpecParams {
    /// Path to the `.k` file to delete relative to `.ael/`. It must end in `.k` and stay inside
    /// `.ael/`: no `..`, no `.gen` or `.git` part, and no symlinks.
    pub path: String,
}

/// Parameters for `ael_lock` (`ael mcp --architect` only).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LockParams {
    /// `"json"` (default) or `"markdown"`.
    #[serde(
        default = "default_json_format",
        deserialize_with = "de_null_json_format"
    )]
    pub format: OutputFormat,
}

impl Default for LockParams {
    fn default() -> Self {
        Self {
            format: OutputFormat::Json,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_tool_path_parameters_say_how_paths_are_confined() {
        for schema in [
            schemars::schema_for!(WriteSpecParams),
            schemars::schema_for!(DeleteSpecParams),
        ] {
            let description = schema.as_value()["properties"]["path"]["description"]
                .as_str()
                .expect("path description")
                .to_owned();
            assert!(
                description.contains("no `..`, no `.gen` or `.git` part, and no symlinks"),
                "{description}"
            );
        }
    }

    /// Unknown keys must be parameter errors: a misspelled base would otherwise deserialize
    /// silently and diff `HEAD..WORKTREE` instead of the caller's intended base.
    #[test]
    fn diff_params_reject_unknown_fields() {
        let error = serde_json::from_value::<DiffParams>(serde_json::json!({ "base_rev": "main" }))
            .expect_err("`base_rev` is not an `ael_diff` field (use `base`)");
        assert!(error.to_string().contains("unknown field"), "{error}");
    }

    #[test]
    fn spec_params_reject_the_removed_rel_path_alias() {
        let write = serde_json::json!({ "rel_path": "extra.k", "content": "" });
        let error = serde_json::from_value::<WriteSpecParams>(write).expect_err("alias removed");
        assert!(error.to_string().contains("unknown field"), "{error}");
        let delete = serde_json::json!({ "rel_path": "extra.k" });
        let error = serde_json::from_value::<DeleteSpecParams>(delete).expect_err("alias removed");
        assert!(error.to_string().contains("unknown field"), "{error}");
    }

    #[test]
    fn inspect_params_need_targets_or_kind_but_not_both() {
        let parse = |value| {
            <(InspectAction, OutputFormat)>::try_from(
                serde_json::from_value::<InspectParams>(value).unwrap(),
            )
        };
        let none = parse(serde_json::json!({})).expect_err("nothing to inspect");
        assert!(none.to_string().contains("`ael_map`"), "{none}");
        let both = parse(serde_json::json!({ "targets": ["core"], "kind": "component" }))
            .expect_err("exclusive");
        assert!(both.to_string().contains("cannot be combined"), "{both}");
        assert!(matches!(
            parse(serde_json::json!({ "kind": "component" })),
            Ok((InspectAction::ByKind(EntityKind::Component), _))
        ));
        assert!(matches!(
            parse(serde_json::json!({ "targets": [" core "] })),
            Ok((InspectAction::Context(targets), _)) if targets == ["core"]
        ));
    }
}
