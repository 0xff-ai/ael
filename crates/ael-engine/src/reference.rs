//! Live reference data for the CLI and the Workbench.

use std::fmt::Write as _;

use ael_ast::EXCLUDED_DIRS;
#[cfg(test)]
use ael_ast::LanguageId;
use ael_model::{PackId, Rule, RuleCategory, Severity, VariantArray as _};
use itertools::Itertools as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{EngineError, EngineResult};
use crate::render::{code_list, md_cell};
use crate::vet::DepthAdvisory;

pub use ael_kcl::{
    CompactTemplateState, FieldDoc, FieldRequirement, FunctionDoc, InheritedFieldDoc, ModuleDoc,
    OntologyReference, SchemaDoc, TypeAliasDoc, load_ontology_reference as ontology,
};

/// One section of an `ael doc` report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(description = "Single resolved documentation section returned by [`doc_reference`].")]
pub struct DocSection {
    pub topic: String,
    pub kind: String,
    pub markdown: String,
    /// The rules behind a `rules` section, as data. Absent for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<RulesReference>,
}

/// The `ael doc --json` report: the topics asked for, whether `--full` was set, and one section
/// per topic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DocReport {
    pub topics: Vec<String>,
    pub full: bool,
    pub sections: Vec<DocSection>,
}

impl DocReport {
    /// Render all resolved documentation sections as deterministic GitHub-Flavored Markdown.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        if self.sections.is_empty() {
            return String::new();
        }
        if self.sections.len() == 1 {
            return ensure_trailing_newline(&self.sections[0].markdown);
        }

        let mut out = String::new();
        for (idx, section) in self.sections.iter().enumerate() {
            if idx > 0 {
                let continues_module =
                    section.kind == "schema" && section.markdown.trim_start().starts_with("### ");
                if continues_module {
                    out.push('\n');
                } else {
                    out.push_str("\n---\n\n");
                }
            }
            out.push_str(section.markdown.trim_end());
            out.push('\n');
        }
        out
    }
}

/// Example configuration and ignore defaults used by initialization and indexing.
/// Manifest-relevant capabilities exposed by a registered language pack.
pub struct ManifestLanguage {
    pub id: &'static str,
    pub display_name: &'static str,
    pub accepts_source_roots: bool,
    pub dir_entry_suffixes: &'static [&'static str],
    pub has_auto_ignored_files: bool,
}

impl ManifestLanguage {
    fn from_meta(meta: &'static ael_ast::LanguageMeta) -> Self {
        Self {
            id: meta.id.as_str(),
            display_name: meta.display_name,
            accepts_source_roots: meta.accepts_source_roots,
            dir_entry_suffixes: meta.dir_entry_suffixes,
            has_auto_ignored_files: ael_langs::builtins().suggests_ignores(meta.id),
        }
    }

    /// Directory entry filenames (for example `index.ts` or `__init__.py`).
    pub fn barrel_entries(&self) -> impl Iterator<Item = &str> {
        self.dir_entry_suffixes
            .iter()
            .map(|suffix| suffix.trim_start_matches('/'))
    }
}

pub struct ManifestReference {
    pub example: String,
    pub excluded_dirs: &'static [&'static str],
    pub auto_ignore_dirs: &'static [&'static str],
    pub languages: Vec<ManifestLanguage>,
}

impl ManifestReference {
    /// Enabled language packs that accept `[ael.source_roots]` entries.
    pub fn source_root_languages(&self) -> impl Iterator<Item = &ManifestLanguage> {
        self.languages.iter().filter(|l| l.accepts_source_roots)
    }

    /// Enabled language packs that contribute file or tool-config auto-ignores.
    pub fn auto_ignore_languages(&self) -> impl Iterator<Item = &ManifestLanguage> {
        self.languages.iter().filter(|l| l.has_auto_ignored_files)
    }

    /// Representative directory-entry barrel filenames across all registered packs.
    pub fn barrel_entries(&self) -> impl Iterator<Item = &str> {
        self.languages
            .iter()
            .flat_map(ManifestLanguage::barrel_entries)
    }
}

/// Build the example with the same generator as `ael init`.
#[must_use]
pub fn manifest() -> ManifestReference {
    ManifestReference {
        example: ael_kcl::render_manifest(
            "my_service",
            &[PackId::Security],
            &["fixtures/**".to_owned(), "generated/**".to_owned()],
        ),
        excluded_dirs: &EXCLUDED_DIRS,
        auto_ignore_dirs: crate::ignore::AUTO_IGNORE_DIRS,
        languages: ael_langs::builtins()
            .languages()
            .map(ManifestLanguage::from_meta)
            .collect(),
    }
}

/// Render `ael doc languages` from the built-in registry: extensions, `@ael-label` comment forms,
/// symbol separators and per-language notes.
#[must_use]
pub fn render_languages() -> String {
    let mut out = String::from(
        "# Languages\n\nAEL parses these languages with Tree-sitter. A file's extension picks its language.\n",
    );
    for meta in ael_langs::builtins().languages() {
        render_language_section(&mut out, meta);
    }
    out
}

/// Render capability and syntax reference for a single language by id (e.g. `rust` or `lang:rust`).
#[must_use]
pub fn render_language(id: &str) -> Option<String> {
    let bare = id.strip_prefix("lang:").unwrap_or(id);
    let meta = ael_langs::builtins()
        .languages()
        .find(|meta| meta.id.as_str().eq_ignore_ascii_case(bare))?;
    let mut out = String::new();
    render_language_section(&mut out, meta);
    Some(out)
}

fn render_language_section(out: &mut String, meta: &'static ael_ast::LanguageMeta) {
    let extensions = code_list(meta.extensions.iter().map(|ext| format!(".{ext}")));
    let label_forms = code_list(meta.label_comment_forms);
    let separator = if meta.accepts_dot_anchor_separator {
        "`::` or `.`"
    } else {
        "`::`"
    };
    let caps = crate::features::language_capabilities(meta.id.as_str(), meta.capabilities);
    let _ = writeln!(out, "\n## {}\n", meta.display_name);
    let _ = writeln!(out, "- Feature id: `lang:{}`", meta.id);
    let _ = writeln!(out, "- Extensions: {extensions}");
    let _ = writeln!(out, "- Label comments: {label_forms}");
    let _ = writeln!(out, "- Symbol separator: {separator}");
    let _ = writeln!(
        out,
        "- Import resolution: `{}` (re-export forwarding: {}, flat namespace: {})",
        caps.import_precision, caps.reexport_forwarding, caps.flat_namespace
    );
    let _ = writeln!(
        out,
        "- Test entry detection: `{}`",
        caps.test_entry_detection
    );
    if !caps.known_limits.is_empty() {
        let _ = writeln!(out, "- Known limits: {}", caps.known_limits.join("; "));
    }
    for note in meta.notes {
        let _ = writeln!(out, "- {note}");
    }
}

fn ensure_trailing_newline(text: &str) -> String {
    if text.ends_with('\n') {
        text.to_owned()
    } else {
        format!("{text}\n")
    }
}

/// Live metadata for a single AEL rule extracted from [`Rule::ALL`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RuleDoc {
    pub slug: String,
    pub category: RuleCategory,
    pub severity: Severity,
    pub waivable: bool,
    /// One sentence saying what the rule checks and when it fires.
    pub statement: String,
    pub fix_in_code: String,
    pub escalate_hint: String,
}

/// Complete or filtered live AEL rule registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RulesReference {
    pub rules: Vec<RuleDoc>,
    /// `ael vet` advisories. Filled only for the whole registry (`ael doc rules`).
    pub advisories: Vec<DepthAdvisoryDoc>,
}

/// One `ael vet` advisory, from [`DepthAdvisory::TABLE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DepthAdvisoryDoc {
    pub slug: String,
    pub statement: String,
}

/// Load the live AEL rule registry from [`Rule::ALL`], optionally filtered by an
/// exact [`RuleCategory`] name (case-insensitive, e.g. `"security"`, `"arch"`) or an exact
/// [`Rule`] slug (case-insensitive, e.g. `"security/taint"`, `"arch/visibility"`).
///
/// # Errors
/// Returns [`EngineError::InvalidInput`] if `filter` is non-empty and matches neither a known
/// category nor a known rule slug.
pub fn rules_reference(filter: Option<&str>) -> EngineResult<RulesReference> {
    let Some(query) = filter.map(str::trim).filter(|q| !q.is_empty()) else {
        return Ok(RulesReference {
            rules: Rule::ALL.into_iter().map(rule_to_doc).collect(),
            advisories: depth_advisory_docs(),
        });
    };

    let normalized = query.to_ascii_lowercase();
    if let Ok(category) = normalized.parse::<RuleCategory>() {
        let rules = Rule::ALL
            .into_iter()
            .filter(|rule| rule.category() == category)
            .map(rule_to_doc)
            .collect();
        return Ok(RulesReference {
            rules,
            advisories: Vec::new(),
        });
    }

    if let Ok(rule) = normalized.parse::<Rule>() {
        return Ok(RulesReference {
            rules: vec![rule_to_doc(rule)],
            advisories: Vec::new(),
        });
    }

    let categories = RuleCategory::VARIANTS.iter().map(AsRef::as_ref).join(", ");
    Err(EngineError::InvalidInput(format!(
        "unknown rule or category `{query}` (available categories: {categories}; example rule slug: `security/taint`)"
    )))
}

impl RulesReference {
    /// Render a compact 1-line-per-rule Markdown table (`Rule | Category | Severity | Waivable | Statement`).
    #[must_use]
    pub fn render_compact_table(&self) -> String {
        let mut out = String::from("# AEL rules index\n\n");
        out.push_str(
            "Use `ael doc <category|rule-slug>` (or `ael doc rules --full`) for fix and escalation guidance.\n\n",
        );
        out.push_str("| Rule | Category | Severity | Waivable | Statement |\n");
        out.push_str("| --- | --- | --- | --- | --- |\n");

        for rule in &self.rules {
            let severity = match rule.severity {
                Severity::Error => "error",
                Severity::Warning => "warning",
            };
            let waivable = if rule.waivable { "yes" } else { "no" };
            let statement = md_cell(&rule.statement);
            let _ = writeln!(
                out,
                "| `{}` | `{}` | `{severity}` | {waivable} | {statement} |",
                rule.slug,
                rule.category.as_ref()
            );
        }

        self.render_advisories(&mut out);
        out
    }

    /// Render this rule reference as deterministic GitHub-Flavored Markdown grouped by
    /// [`RuleCategory`].
    #[must_use]
    pub fn render_markdown(&self) -> String {
        let mut out = String::from("# AEL rules reference\n");

        for &category in RuleCategory::VARIANTS {
            let group: Vec<&RuleDoc> = self
                .rules
                .iter()
                .filter(|rule| rule.category == category)
                .collect();
            if group.is_empty() {
                continue;
            }

            let _ = writeln!(out, "\n## Category `{}`\n", category.as_ref());
            let _ = writeln!(out, "{}", category_summary(category));

            for rule in group {
                let severity = match rule.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                };
                let waivable = if rule.waivable { "yes" } else { "no" };

                let _ = writeln!(out, "\n### `{}`\n", rule.slug);
                let _ = writeln!(out, "{}\n", rule.statement);
                let _ = writeln!(out, "- **Default severity:** `{severity}`");
                let _ = writeln!(out, "- **Waivable:** {waivable}");
                let _ = writeln!(out, "- **Fix in code:** {}", rule.fix_in_code);
                let _ = writeln!(out, "- **Escalate:** {}", rule.escalate_hint);
            }
        }

        self.render_advisories(&mut out);
        out
    }

    /// Append the `ael vet` advisories as a list. Rule slugs stay the only first-column
    /// table cells, because `ui/src/ael/schema.test.ts` reads them from there.
    fn render_advisories(&self, out: &mut String) {
        if self.advisories.is_empty() {
            return;
        }
        out.push_str("\n## Modeling advisories\n\n");
        out.push_str("`ael vet` reports these advisories. They do not affect its exit status.\n\n");
        for advisory in &self.advisories {
            let _ = writeln!(out, "- `{}`: {}", advisory.slug, advisory.statement);
        }
    }
}

fn depth_advisory_docs() -> Vec<DepthAdvisoryDoc> {
    DepthAdvisory::TABLE
        .iter()
        .map(|&(slug, statement)| DepthAdvisoryDoc {
            slug: slug.to_owned(),
            statement: statement.to_owned(),
        })
        .collect()
}

fn rule_to_doc(rule: Rule) -> RuleDoc {
    let (fix_in_code, escalate_hint) = rule.guidance();
    RuleDoc {
        slug: rule.as_str().to_owned(),
        category: rule.category(),
        severity: rule.default_severity(),
        waivable: rule.is_waivable(),
        statement: rule.statement().to_owned(),
        fix_in_code: fix_in_code.to_owned(),
        escalate_hint: escalate_hint.to_owned(),
    }
}

const fn category_summary(category: RuleCategory) -> &'static str {
    match category {
        RuleCategory::Spec => {
            "Structural, referential, and read-only integrity of `.ael/` specs (non-waivable errors)."
        }
        RuleCategory::Arch => {
            "Architectural boundary, dependency, state-access, effect, invariant-coverage, and deprecation rules."
        }
        RuleCategory::Security => {
            "Opt-in Security Pack trust-boundary, taint, and secret-isolation rules."
        }
        RuleCategory::Bind => {
            "Static code-to-spec binding rules (`code`, `verifiers`, `gaps`; `bind/unbound-file` is non-waivable)."
        }
        RuleCategory::Drift => {
            "Blocking changes to signatures, labels or verifiers. Only signature changes allow scoped waivers."
        }
        RuleCategory::Pin => "Non-waivable warnings to review bindings and refresh the pins.",
        RuleCategory::Verify => "Warnings to rerun verifiers for affected invariants.",
        RuleCategory::Index => "Warnings about incomplete source indexing and import resolution.",
        RuleCategory::Config => "Warnings about repository configuration.",
        RuleCategory::Lint => "Quality warnings (waivable; fail `ael check --strict`).",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_reference_covers_all_rules_filters_and_renders_markdown() {
        let full = rules_reference(None).expect("full rules reference");
        assert!(!full.rules.is_empty());

        let blank = rules_reference(Some(" ")).expect("whitespace filter returns full");
        assert_eq!(full, blank);

        let sec = rules_reference(Some("SECURITY")).expect("case-insensitive category filter");
        assert!(!sec.rules.is_empty());
        assert!(
            sec.rules
                .iter()
                .all(|r| r.category == RuleCategory::Security)
        );

        let single = rules_reference(Some("arch/visibility")).expect("exact rule slug filter");
        assert_eq!(single.rules.len(), 1);
        assert_eq!(single.rules[0].slug, "arch/visibility");

        let md = single.render_markdown();
        assert!(md.contains("arch/visibility"));

        let err = rules_reference(Some("not-a-rule")).expect_err("unknown rule must fail");
        assert!(matches!(err, EngineError::InvalidInput(_)));
    }

    #[test]
    fn languages_topic_lists_every_language_with_its_notes() {
        let md = render_languages();
        for meta in ael_langs::builtins().languages() {
            let lang = meta.id;
            assert!(
                md.contains(&format!("\n## {}\n", meta.display_name)),
                "missing {lang}:\n{md}"
            );
            for ext in meta.extensions {
                assert!(md.contains(&format!("`.{ext}`")), "missing `.{ext}`");
            }
            for form in meta.label_comment_forms {
                assert!(md.contains(&format!("`{form}`")), "missing `{form}`");
            }
            for note in meta.notes {
                assert!(md.contains(&format!("- {note}\n")), "missing note: {note}");
            }
        }
    }

    #[test]
    fn every_rule_statement_is_one_plain_sentence() {
        for rule in Rule::ALL {
            let statement = rule.statement();
            assert!(statement.starts_with("Fires "), "{rule}: {statement}");
            assert!(statement.ends_with('.'), "{rule}: {statement}");
            assert!(
                !statement.trim_end_matches('.').contains(". "),
                "{rule} statement has more than one sentence: {statement}"
            );
            for forbidden in ['|', '\n', '\u{b7}'] {
                assert!(!statement.contains(forbidden), "{rule}: {statement}");
            }
        }
    }

    /// The `ael doc languages` section for one language, up to the next heading.
    fn language_section(language: LanguageId) -> String {
        let md = render_languages();
        let heading = format!(
            "\n## {}\n",
            ael_langs::builtins().meta_expect(language).display_name
        );
        let rest = md.split(&heading).nth(1).expect("language section");
        rest.split("\n## ").next().unwrap_or(rest).to_owned()
    }

    #[test]
    fn languages_topic_renders_a_section_for_every_registered_language() {
        for meta in ael_langs::builtins().languages() {
            let section = language_section(meta.id);
            assert!(!section.is_empty(), "{}: empty section", meta.id);
        }
    }

    #[test]
    fn depth_advisory_display_takes_its_slug_from_the_table() {
        let entity: ael_model::EntityKey = "state.fixture::cold".parse().expect("entity key");
        let advisories = [
            DepthAdvisory::NoTransitions {
                entity: entity.clone(),
            },
            DepthAdvisory::IsolatedPhase {
                entity: entity.clone(),
                phase: "idle".to_owned(),
            },
            DepthAdvisory::CatchallComponent {
                entity,
                glob: "src/**".to_owned(),
            },
        ];
        for (advisory, (slug, _)) in advisories.iter().zip(DepthAdvisory::TABLE) {
            assert_eq!(advisory.slug(), slug);
            assert!(
                advisory.to_string().starts_with(&format!("{slug}: ")),
                "{advisory}"
            );
        }
    }
}
