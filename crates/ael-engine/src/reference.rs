//! Live reference data for the CLI and the Workbench.

use std::fmt::Write as _;

use ael_ast::{EXCLUDED_DIRS, LanguageId};
use ael_model::{PackId, Rule, RuleCategory, Severity, VariantArray as _};
use itertools::Itertools as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::drift::DEFAULT_PRODUCTION_IGNORES;
use crate::error::{EngineError, EngineResult};
use crate::ignore::AUTO_IGNORE_DIRS;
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
    /// The KCL ontology and pack schemas behind a `schema` section, as data. Absent for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<OntologyReference>,
    /// The language pack metadata behind a `languages` section, as data. Absent for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub languages: Option<LanguagesReference>,
    /// The domain pack metadata behind a `packs` section, as data. Absent for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packs: Option<PacksReference>,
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
pub struct ManifestReference {
    pub example: String,
    pub excluded_dirs: &'static [&'static str],
    pub production_ignores: &'static [&'static str],
    pub auto_ignore_dirs: &'static [&'static str],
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
        production_ignores: DEFAULT_PRODUCTION_IGNORES,
        auto_ignore_dirs: AUTO_IGNORE_DIRS,
    }
}

/// Live metadata for a single built-in language pack extracted from [`LanguageId`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LanguageDoc {
    pub id: String,
    pub display_name: String,
    pub code_fence_tag: String,
    pub extensions: Vec<String>,
    pub label_comment_forms: Vec<String>,
    pub accepts_dot_anchor_separator: bool,
    pub experimental: bool,
    pub notes: Vec<String>,
}

/// Complete or single-language live language pack reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LanguagesReference {
    pub languages: Vec<LanguageDoc>,
}

impl LanguagesReference {
    /// Render the language pack reference as deterministic GitHub-Flavored Markdown.
    #[must_use]
    pub fn render_markdown(&self) -> String {
        if let [single] = self.languages.as_slice() {
            let mut out = format!("# {}\n\n", single.display_name);
            write_language_bullets(&mut out, single);
            return out;
        }
        let mut out = String::from(
            "# Languages\n\nAEL parses these languages with Tree-sitter. A file's extension picks its language.\n",
        );
        for lang in &self.languages {
            let _ = writeln!(out, "\n## {}\n", lang.display_name);
            write_language_bullets(&mut out, lang);
        }
        out
    }
}

fn write_language_bullets(out: &mut String, lang: &LanguageDoc) {
    let extensions = code_list(lang.extensions.iter().map(|ext| format!(".{ext}")));
    let label_forms = code_list(&lang.label_comment_forms);
    let separator = if lang.accepts_dot_anchor_separator {
        "`::` or `.`"
    } else {
        "`::`"
    };
    if lang.experimental {
        let _ = writeln!(out, "- Status: Experimental (enabled by default)");
    }
    let _ = writeln!(out, "- Extensions: {extensions}");
    let _ = writeln!(out, "- Label comments: {label_forms}");
    let _ = writeln!(out, "- Symbol separator: {separator}");
    for note in &lang.notes {
        let _ = writeln!(out, "- {note}");
    }
}

fn language_doc(lang: LanguageId) -> LanguageDoc {
    LanguageDoc {
        id: lang.as_str().to_owned(),
        display_name: lang.display_name().to_owned(),
        code_fence_tag: lang.code_fence_tag().to_owned(),
        extensions: lang
            .extensions()
            .iter()
            .map(|ext| (*ext).to_owned())
            .collect(),
        label_comment_forms: lang
            .label_comment_forms()
            .iter()
            .map(|form| (*form).to_owned())
            .collect(),
        accepts_dot_anchor_separator: lang.accepts_dot_anchor_separator(),
        experimental: lang.is_experimental(),
        notes: lang.notes().iter().map(|note| (*note).to_owned()).collect(),
    }
}

/// Match a language identifier, display name, fence tag, or extension (case-insensitive).
#[must_use]
pub fn resolve_language(query: &str) -> Option<LanguageId> {
    let q = query.trim().trim_start_matches('.').to_ascii_lowercase();
    if q.is_empty() {
        return None;
    }
    LanguageId::ALL.iter().copied().find(|lang| {
        lang.as_str() == q
            || lang.display_name().eq_ignore_ascii_case(&q)
            || lang.code_fence_tag() == q
            || (lang == &LanguageId::TypeScript && q == "javascript")
            || lang.extensions().iter().any(|ext| *ext == q)
    })
}

/// Load the live language pack reference, optionally filtered to one language.
///
/// # Errors
/// Returns [`EngineError::UnknownTopic`] if `filter` does not match a built-in language pack.
pub fn languages_reference(filter: Option<&str>) -> EngineResult<LanguagesReference> {
    let Some(query) = filter.map(str::trim).filter(|q| !q.is_empty()) else {
        return Ok(LanguagesReference {
            languages: LanguageId::ALL.iter().copied().map(language_doc).collect(),
        });
    };
    let lang = resolve_language(query)
        .ok_or_else(|| EngineError::UnknownTopic(format!("languages/{query}")))?;
    Ok(LanguagesReference {
        languages: vec![language_doc(lang)],
    })
}

/// Render `ael doc languages` from [`LanguageId`]: extensions, `@ael-label` comment forms,
/// symbol separators and per-language notes.
#[must_use]
pub fn render_languages() -> String {
    languages_reference(None)
        .expect("unfiltered languages reference always succeeds")
        .render_markdown()
}

/// Live metadata for a single opt-in domain pack extracted from [`PackId`], schemas, and rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackDoc {
    pub id: String,
    pub module: String,
    pub title: String,
    pub summary: String,
    pub rules: Vec<String>,
    pub experimental: bool,
}

/// Complete or single-pack live domain pack reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PacksReference {
    pub packs: Vec<PackDoc>,
}

impl PacksReference {
    /// Render the domain pack reference as deterministic GitHub-Flavored Markdown.
    #[must_use]
    pub fn render_markdown(&self, ontology: &OntologyReference) -> String {
        if let [single] = self.packs.as_slice() {
            let mut out = format!(
                "# {} pack (`{}`)\n\n{}\n\nEnable in `.ael/kcl.mod`:\n\n```toml\n[ael]\npacks = [\"{}\"]\n```\n",
                single.title, single.module, single.summary, single.id
            );
            if let Some(module_ref) = ontology.filter(&single.module) {
                let mut state = CompactTemplateState::default();
                let schemas = module_ref.render_compact_templates(ontology, &mut state);
                let _ = write!(out, "\n## Schemas\n\n{}\n", schemas.trim());
            }
            if !single.rules.is_empty()
                && let Ok(rules) = rules_reference(Some(&single.id))
            {
                let _ = write!(out, "\n## Rules\n\n{}\n", rules.render_markdown().trim());
            }
            return out;
        }
        let mut out = String::from(
            "# Packs\n\nOptional domain packs extend AEL with domain-specific schemas and rules. Enable packs under `[ael]` in `.ael/kcl.mod`.\n",
        );
        for pack in &self.packs {
            let _ = writeln!(out, "\n## {} (`{}`)\n", pack.title, pack.module);
            let _ = writeln!(out, "- Enable: `[ael] packs = [\"{}\"]`", pack.id);
            let _ = writeln!(out, "- Summary: {}", pack.summary);
            if !pack.rules.is_empty() {
                let _ = writeln!(out, "- Rules: {}", code_list(&pack.rules));
            }
            let _ = writeln!(out, "- Details: `ael doc packs/{}`", pack.id);
        }
        out
    }
}

fn pack_doc(pack: PackId, ontology: &OntologyReference) -> PackDoc {
    let id = pack.as_ref().to_owned();
    let module = format!("packs.{id}");
    let title = match pack {
        PackId::Security => "Security".to_owned(),
    };
    let summary = ontology
        .modules
        .iter()
        .find(|m| m.module == module)
        .and_then(|m| m.doc.as_deref())
        .and_then(|doc| doc.split("\n\n").next())
        .map(|first| first.split_whitespace().join(" "))
        .unwrap_or_else(|| format!("Opt-in `{module}` domain pack."));
    let rules = rules_reference(Some(&id))
        .map(|r| r.rules.into_iter().map(|rule| rule.slug).collect())
        .unwrap_or_default();
    PackDoc {
        id,
        module,
        title,
        summary,
        rules,
        experimental: false,
    }
}

/// Match a built-in domain pack ID or module name (`security` or `packs.security`).
#[must_use]
pub fn resolve_pack(query: &str) -> Option<PackId> {
    let q = query.trim().to_ascii_lowercase();
    let stripped = q.strip_prefix("packs.").unwrap_or(&q);
    PackId::VARIANTS
        .iter()
        .copied()
        .find(|pack| pack.as_ref() == stripped)
}

/// Load the live domain pack reference, optionally filtered to one pack.
///
/// # Errors
/// Returns [`EngineError::UnknownTopic`] if `filter` does not match a built-in domain pack.
pub fn packs_reference(
    filter: Option<&str>,
    ontology: &OntologyReference,
) -> EngineResult<PacksReference> {
    let Some(query) = filter.map(str::trim).filter(|q| !q.is_empty()) else {
        return Ok(PacksReference {
            packs: PackId::VARIANTS
                .iter()
                .copied()
                .map(|pack| pack_doc(pack, ontology))
                .collect(),
        });
    };
    let pack =
        resolve_pack(query).ok_or_else(|| EngineError::UnknownTopic(format!("packs/{query}")))?;
    Ok(PacksReference {
        packs: vec![pack_doc(pack, ontology)],
    })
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
            "Static code-to-spec binding rules (`owns`, `code`, `verified_by`; `bind/unowned-file` is non-waivable)."
        }
        RuleCategory::Drift => {
            "Blocking changes to signatures, labels or verifiers. Only signature changes allow scoped waivers."
        }
        RuleCategory::Pin => "Non-waivable warnings to review bindings and refresh the pins.",
        RuleCategory::Verify => "Warnings to rerun verifiers for affected invariants.",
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
        for &lang in LanguageId::ALL {
            assert!(
                md.contains(&format!("\n## {}\n", lang.display_name())),
                "missing {lang}:\n{md}"
            );
            for ext in lang.extensions() {
                assert!(md.contains(&format!("`.{ext}`")), "missing `.{ext}`");
            }
            for form in lang.label_comment_forms() {
                assert!(md.contains(&format!("`{form}`")), "missing `{form}`");
            }
            for note in lang.notes() {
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
        let heading = format!("\n## {}\n", language.display_name());
        let rest = md.split(&heading).nth(1).expect("language section");
        rest.split("\n## ").next().unwrap_or(rest).to_owned()
    }

    #[test]
    fn languages_topic_says_c_anchors_pick_the_definition() {
        let c = language_section(LanguageId::C);
        assert!(c.contains("picks the definition over prototypes"), "{c}");
    }

    #[test]
    fn languages_topic_says_rust_test_imports_do_not_count() {
        let rust = language_section(LanguageId::Rust);
        assert!(
            rust.contains("Imports inside `#[cfg(test)]` code"),
            "{rust}"
        );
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
