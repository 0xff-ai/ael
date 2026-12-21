//! Deterministic per-snapshot index fidelity and resolution honesty reporting.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::resolve::ResolutionIssue;
use ael_ast::{IgnoreFilter, RepoFiles, Role, SymbolIndex, SymbolSpan};
use ael_model::ImportPrecisionKind;
use serde::{Deserialize, Serialize};

use crate::features::language_capabilities;

const MAX_FIDELITY_SAMPLES: usize = 8;

/// Bounded example of an unparsed file or import resolution issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct FidelitySample {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub detail: String,
}

/// Source language present in non-ignored repository files whose adapter is compiled but disabled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DisabledLanguageRow {
    pub language: String,
    pub feature_gate: String,
    pub file_count: usize,
}

/// Deterministic per-snapshot import resolution counts across indexed production files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ResolutionIssueCounts {
    pub resolved_symbol: usize,
    pub resolved_file: usize,
    pub unresolved_internal: usize,
    pub ambiguous: usize,
    pub truncated: usize,
    pub unsupported: usize,
}

/// Static resolution limits for one enabled language observed in this repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ActiveLanguageLimit {
    pub language: String,
    pub import_precision: ImportPrecisionKind,
    #[serde(default)]
    pub known_limits: Vec<String>,
}

/// Honest accounting of what AEL's AST index covered, could not parse, or could not resolve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct IndexFidelity {
    pub partial: bool,
    pub scope: String,
    pub indexed_production_files: usize,
    pub indexed_test_files: usize,
    pub ignored_files: usize,
    pub unparsed_files: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unparsed_samples: Vec<FidelitySample>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_languages: Vec<DisabledLanguageRow>,
    pub import_resolution: ResolutionIssueCounts,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issue_samples: Vec<FidelitySample>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub language_limits: Vec<ActiveLanguageLimit>,
    pub coverage_denominator_note: String,
}

fn import_selects_symbols(span: &SymbolSpan, resolution: &ael_ast::ImportResolution) -> bool {
    resolution.names.values().any(|names| !names.is_empty())
        || span
            .import_ref()
            .is_some_and(|import| !import.named_symbols.is_empty())
}

impl IndexFidelity {
    /// Compute deterministic repo-wide fidelity directly from the indexed snapshot.
    #[must_use]
    pub fn compute(
        index: &SymbolIndex,
        repo_files: Option<&RepoFiles>,
        ignore: &IgnoreFilter,
    ) -> Self {
        let mut indexed_production_files = 0usize;
        let mut indexed_test_files = 0usize;
        for (_, role) in index.all_indexed_files() {
            match role {
                Role::Production => indexed_production_files += 1,
                Role::Test => indexed_test_files += 1,
                Role::Irrelevant => {}
            }
        }

        let mut ignored_files = 0usize;
        let mut disabled_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        let enabled = index.enabled_languages();
        if let Some(files) = repo_files {
            for path in files.paths() {
                if ignore.is_ignored(path) {
                    ignored_files += 1;
                    continue;
                }
                if let Some(meta) = ael_langs::builtins().language_for_path(Path::new(path))
                    && !enabled.contains(meta.id)
                {
                    *disabled_counts.entry(meta.id.as_str()).or_default() += 1;
                }
            }
        }
        let disabled_languages: Vec<DisabledLanguageRow> = disabled_counts
            .into_iter()
            .map(|(lang, file_count)| DisabledLanguageRow {
                language: lang.to_owned(),
                feature_gate: format!("lang:{lang}"),
                file_count,
            })
            .collect();

        let mut unparsed_files = 0usize;
        let mut unparsed_samples = Vec::new();
        let mut seen_unparsed = BTreeSet::new();
        for issue in index.lower_issues() {
            seen_unparsed.insert(issue.file.to_string());
            unparsed_files += 1;
            if unparsed_samples.len() < MAX_FIDELITY_SAMPLES {
                unparsed_samples.push(FidelitySample {
                    file: issue.file.to_string(),
                    line: None,
                    detail: issue.message.clone(),
                });
            }
        }
        for file in index.recovered_parse_files() {
            if !seen_unparsed.insert(file.to_owned()) {
                continue;
            }
            unparsed_files += 1;
            if unparsed_samples.len() < MAX_FIDELITY_SAMPLES {
                unparsed_samples.push(FidelitySample {
                    file: file.to_owned(),
                    line: None,
                    detail: "Recovered from tree-sitter syntax error(s)".to_owned(),
                });
            }
        }

        let mut import_resolution = ResolutionIssueCounts::default();
        let mut issue_samples = Vec::new();
        let mut prod_files: Vec<&str> = index.parsed_files().collect();
        prod_files.sort_unstable();

        for file in prod_files {
            for span in index.file_imports(file) {
                let outcome = index.resolve_import_for_scan_outcome(span);
                if outcome.issues.is_empty() {
                    if !outcome.resolution.files.is_empty() {
                        if import_selects_symbols(span, &outcome.resolution) {
                            import_resolution.resolved_symbol += 1;
                        } else {
                            import_resolution.resolved_file += 1;
                        }
                    }
                    continue;
                }
                for issue in &outcome.issues {
                    if matches!(
                        issue,
                        ResolutionIssue::ClaimedLocalMiss { .. }
                            | ResolutionIssue::Unresolved { .. }
                    ) && span.import_ref().is_some_and(|r| {
                        is_ignored_relative_target(file, &r.specifier, ignore, repo_files)
                    }) {
                        continue;
                    }
                    let label = match issue {
                        ResolutionIssue::Truncated => {
                            import_resolution.truncated += 1;
                            "truncated import resolution"
                        }
                        ResolutionIssue::Ambiguous { .. } => {
                            import_resolution.ambiguous += 1;
                            "ambiguous import target"
                        }
                        ResolutionIssue::ClaimedLocalMiss { .. }
                        | ResolutionIssue::Unresolved { .. } => {
                            import_resolution.unresolved_internal += 1;
                            "unresolved internal import"
                        }
                        ResolutionIssue::Unsupported => {
                            import_resolution.unsupported += 1;
                            "unsupported import resolution"
                        }
                    };
                    if issue_samples.len() < MAX_FIDELITY_SAMPLES {
                        let spec = span
                            .import_ref()
                            .map(|r| r.specifier.as_str())
                            .unwrap_or(&span.name);
                        issue_samples.push(FidelitySample {
                            file: file.to_owned(),
                            line: Some(span.start_line()),
                            detail: format!("{label} `{spec}`"),
                        });
                    }
                }
            }
        }

        let mut language_limits: Vec<ActiveLanguageLimit> = index
            .indexed_languages()
            .iter()
            .map(|&id| {
                let meta = ael_langs::builtins().meta_expect(id);
                let caps = language_capabilities(meta.id.as_str(), meta.capabilities);
                ActiveLanguageLimit {
                    language: meta.id.to_string(),
                    import_precision: caps.import_precision,
                    known_limits: caps.known_limits,
                }
            })
            .collect();
        language_limits.sort_by(|a, b| a.language.cmp(&b.language));

        let has_no_import_lang = language_limits
            .iter()
            .any(|l| l.import_precision == ImportPrecisionKind::None);

        let partial = unparsed_files > 0
            || !disabled_languages.is_empty()
            || import_resolution.unresolved_internal > 0
            || import_resolution.ambiguous > 0
            || import_resolution.truncated > 0
            || import_resolution.unsupported > 0
            || has_no_import_lang;

        let coverage_denominator_note = format!(
            "Symbol coverage counts indexed production files only ({indexed_production_files} prod; {indexed_test_files} test files excluded from production denominator). Zero observed hits means none observed within indexed resolution limits, not proven absent."
        );

        Self {
            partial,
            scope: "repo-wide".to_owned(),
            indexed_production_files,
            indexed_test_files,
            ignored_files,
            unparsed_files,
            unparsed_samples,
            disabled_languages,
            import_resolution,
            issue_samples,
            language_limits,
            coverage_denominator_note,
        }
    }

    /// Compact one-line Markdown warning banner emitted only when `partial == true`.
    #[must_use]
    pub fn warning_banner(&self) -> Option<String> {
        if !self.partial {
            return None;
        }
        let mut parts = Vec::new();
        if self.unparsed_files > 0 {
            parts.push(format!("{} unparsed file(s)", self.unparsed_files));
        }
        if !self.disabled_languages.is_empty() {
            let summary: Vec<String> = self
                .disabled_languages
                .iter()
                .map(|d| format!("{}: {}", d.language, d.file_count))
                .collect();
            parts.push(format!("disabled language(s) ({})", summary.join(", ")));
        }
        let ir = &self.import_resolution;
        if ir.unresolved_internal > 0 {
            parts.push(format!(
                "{} unresolved internal import(s)",
                ir.unresolved_internal
            ));
        }
        if ir.ambiguous > 0 {
            parts.push(format!("{} ambiguous import(s)", ir.ambiguous));
        }
        if ir.truncated > 0 {
            parts.push(format!("{} truncated import(s)", ir.truncated));
        }
        if ir.unsupported > 0 {
            parts.push(format!("{} unsupported import(s)", ir.unsupported));
        }
        let no_import: Vec<&str> = self
            .language_limits
            .iter()
            .filter(|l| l.import_precision == ImportPrecisionKind::None)
            .map(|l| l.language.as_str())
            .collect();
        if !no_import.is_empty() {
            parts.push(format!("no import resolution for {}", no_import.join(", ")));
        }
        Some(format!(
            "! Partial index: {}. Run `ael scan --section fidelity` for details.",
            parts.join(", ")
        ))
    }
}

/// Returns true when a relative import specifier (e.g. `./schema.generated`) resolves to an
/// existing repository file explicitly excluded by `[ael] ignore`, so configured ignores never
/// trigger false `partial` noise while genuinely missing targets still report `ClaimedLocalMiss`.
fn is_ignored_relative_target(
    from_file: &str,
    spec: &str,
    ignore: &IgnoreFilter,
    repo_files: Option<&RepoFiles>,
) -> bool {
    let Some(files) = repo_files else {
        return false;
    };
    if !spec.starts_with("./") && !spec.starts_with("../") {
        return false;
    }
    let clean = spec.split(['?', '#']).next().unwrap_or(spec);
    let base_dir = ael_ast::paths::dir_of(from_file);
    let Some(resolved) = ael_ast::normalize_rel_path(base_dir, clean) else {
        return false;
    };
    let exists_and_ignored = |path: &str| files.contains(path) && ignore.is_ignored(path);
    if exists_and_ignored(&resolved) {
        return true;
    }
    const EXTS: &[&str] = &[
        ".ts",
        ".tsx",
        ".mts",
        ".cts",
        ".js",
        ".jsx",
        ".mjs",
        ".cjs",
        "/index.ts",
        "/index.tsx",
        "/index.js",
        "/index.jsx",
    ];
    EXTS.iter()
        .any(|ext| exists_and_ignored(&format!("{resolved}{ext}")))
}
