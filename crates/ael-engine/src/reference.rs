//! Live ontology schema and rule introspection for the CLI and the Workbench.

use std::fmt::Write as _;

use ael_ast::LanguageId;
use ael_kcl::CompactTemplateState;
use ael_model::{Rule, RuleCategory, Severity, VariantArray as _};
use askama::Template;
use itertools::Itertools as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{EngineError, EngineResult};
use crate::guide::GuideTopic;
use crate::render::{code_list, md_cell};
use crate::session::DepthAdvisory;

pub use ael_kcl::{
    FieldDoc, FieldRequirement, FunctionDoc, InheritedFieldDoc, ModuleDoc, OntologyReference,
    SchemaDoc, TypeAliasDoc,
};

/// Single resolved documentation section returned by [`doc_reference`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

/// Resolve one or more unified documentation topics (`overview`, `authoring`, `workflow`,
/// `kcl.mod`, `schema`, `rules`, `languages`, rule categories/slugs, or ontology modules/schemas/types/functions).
///
/// When `topics` is empty, returns a compact documentation index (`< 1.5 KB`). When `full` is
/// `false`, `"schema"` renders the compact schema index, `"rules"` renders a 1-line-per-rule
/// summary table, and individual schema topics render compact KCL templates with deduplicated
/// module headings and single-pass helper inlining.
///
/// # Errors
/// Returns [`EngineError::UnknownTopic`] if any requested topic does not match a known guide,
/// rule category/slug, or ontology schema/type/function/module.
pub fn doc_reference(topics: &[String], full: bool) -> EngineResult<DocReport> {
    let normalized: Vec<String> = topics
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect();

    if normalized.is_empty() {
        return Ok(DocReport {
            topics: Vec::new(),
            full,
            sections: vec![DocSection {
                topic: "index".to_owned(),
                kind: "index".to_owned(),
                markdown: render_doc_index(),
                rules: None,
            }],
        });
    }

    let full_ontology = ael_kcl::load_ontology_reference();
    let mut template_state = CompactTemplateState::default();
    if !full {
        for raw_topic in &normalized {
            if let Some(filtered) = resolve_schema_only_filter(raw_topic, &full_ontology) {
                for module in &filtered.modules {
                    for schema in &module.schemas {
                        template_state.rendered_schemas.insert(schema.name.clone());
                    }
                }
            }
        }
    }

    let mut sections = Vec::with_capacity(normalized.len());

    for raw_topic in &normalized {
        sections.push(resolve_doc_topic(
            raw_topic,
            full,
            &full_ontology,
            &mut template_state,
        )?);
    }

    Ok(DocReport {
        topics: normalized,
        full,
        sections,
    })
}

fn resolve_schema_only_filter(
    raw_topic: &str,
    full_ontology: &OntologyReference,
) -> Option<OntologyReference> {
    let lower = raw_topic.to_ascii_lowercase();
    if lower == LANGUAGES_TOPIC {
        return None;
    }
    if matches!(lower.as_str(), "schema" | "rules") || raw_topic.parse::<GuideTopic>().is_ok() {
        return None;
    }
    if is_exact_schema_name(raw_topic, full_ontology) {
        return full_ontology.filter(raw_topic);
    }
    if rules_reference(Some(raw_topic)).is_ok() {
        return None;
    }
    full_ontology.filter(raw_topic)
}

fn resolve_doc_topic(
    raw_topic: &str,
    full: bool,
    full_ontology: &OntologyReference,
    template_state: &mut CompactTemplateState,
) -> EngineResult<DocSection> {
    let lower = raw_topic.to_ascii_lowercase();

    if lower == LANGUAGES_TOPIC {
        template_state.last_module = None;
        return Ok(DocSection {
            topic: LANGUAGES_TOPIC.to_owned(),
            kind: LANGUAGES_TOPIC.to_owned(),
            markdown: render_languages(),
            rules: None,
        });
    }

    if lower == "schema" {
        template_state.last_module = None;
        let markdown = if full {
            full_ontology.render_markdown()
        } else {
            full_ontology.render_compact_index()
        };
        return Ok(DocSection {
            topic: "schema".to_owned(),
            kind: "schema".to_owned(),
            markdown,
            rules: None,
        });
    }

    if lower == "rules" {
        template_state.last_module = None;
        let reference = rules_reference(None)?;
        let markdown = if full {
            reference.render_markdown()
        } else {
            reference.render_compact_table()
        };
        return Ok(DocSection {
            topic: "rules".to_owned(),
            kind: "rules".to_owned(),
            markdown,
            rules: Some(reference),
        });
    }

    if let Ok(guide) = raw_topic.parse::<GuideTopic>() {
        template_state.last_module = None;
        return Ok(DocSection {
            topic: guide.slug().to_owned(),
            kind: "guide".to_owned(),
            markdown: guide.markdown().to_owned(),
            rules: None,
        });
    }

    // Preserve exact case-sensitive PascalCase schema lookups (notably `Bind` vs rule category
    // `bind`) before falling back to case-insensitive rule categories.
    if is_exact_schema_name(raw_topic, full_ontology)
        && let Some(reference) = full_ontology.filter(raw_topic)
    {
        let markdown = if full {
            reference.render_markdown()
        } else {
            reference.render_compact_templates(full_ontology, template_state)
        };
        return Ok(DocSection {
            topic: raw_topic.to_owned(),
            kind: "schema".to_owned(),
            markdown,
            rules: None,
        });
    }

    if let Ok(rules) = rules_reference(Some(raw_topic)) {
        template_state.last_module = None;
        let topic = if rules.rules.len() == 1 {
            rules.rules[0].slug.clone()
        } else {
            lower
        };
        return Ok(DocSection {
            topic,
            kind: "rules".to_owned(),
            markdown: rules.render_markdown(),
            rules: Some(rules),
        });
    }

    if let Some(reference) = full_ontology.filter(raw_topic) {
        let markdown = if full {
            reference.render_markdown()
        } else {
            reference.render_compact_templates(full_ontology, template_state)
        };
        return Ok(DocSection {
            topic: raw_topic.to_owned(),
            kind: "schema".to_owned(),
            markdown,
            rules: None,
        });
    }

    Err(EngineError::UnknownTopic(raw_topic.to_owned()))
}

fn is_exact_schema_name(query: &str, full_ontology: &OntologyReference) -> bool {
    if !query.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        return false;
    }
    full_ontology
        .modules
        .iter()
        .any(|m| m.schemas.iter().any(|s| s.name == query))
}

struct DocIndexGuide {
    slug: &'static str,
    description: &'static str,
}

#[derive(Template)]
#[template(path = "doc_index.md", escape = "none")]
struct DocIndexTemplate {
    guides: Vec<DocIndexGuide>,
    categories: String,
}

fn render_doc_index() -> String {
    let guides = GuideTopic::ALL
        .iter()
        .map(|topic| DocIndexGuide {
            slug: topic.slug(),
            description: topic.description(),
        })
        .collect();
    let categories = code_list(RuleCategory::VARIANTS.iter().map(AsRef::<str>::as_ref));
    DocIndexTemplate { guides, categories }
        .render()
        .expect("doc_index.md template renders")
}

/// Doc topic that lists the supported source languages.
const LANGUAGES_TOPIC: &str = "languages";

/// Render `ael doc languages` from [`LanguageId`]: extensions, `@ael-label` comment forms,
/// symbol separators and per-language notes.
fn render_languages() -> String {
    let mut out = String::from(
        "# Languages\n\nAEL parses these languages with Tree-sitter. A file's extension picks its language.\n",
    );
    for &lang in LanguageId::ALL {
        let extensions = code_list(lang.extensions().iter().map(|ext| format!(".{ext}")));
        let label_forms = code_list(lang.label_comment_forms());
        let separator = if lang.accepts_dot_anchor_separator() {
            "`::` or `.`"
        } else {
            "`::`"
        };
        let _ = writeln!(out, "\n## {}\n", lang.display_name());
        let _ = writeln!(out, "- Extensions: {extensions}");
        let _ = writeln!(out, "- Label comments: {label_forms}");
        let _ = writeln!(out, "- Symbol separator: {separator}");
        for note in lang.notes() {
            let _ = writeln!(out, "- {note}");
        }
    }
    out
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
    /// `ael check --depth` advisories. Filled only for the whole registry (`ael doc rules`).
    pub advisories: Vec<DepthAdvisoryDoc>,
}

/// One `ael check --depth` advisory, from [`DepthAdvisory::TABLE`].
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

    /// Append the `ael check --depth` advisories as a list. Rule slugs stay the only first-column
    /// table cells, because `ui/src/ael/schema.test.ts` reads them from there.
    fn render_advisories(&self, out: &mut String) {
        if self.advisories.is_empty() {
            return;
        }
        out.push_str("\n## Depth advisories\n\n");
        out.push_str(
            "`ael check --depth` reports these advisories. They never fail a check, even with `--strict`.\n\n",
        );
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
        RuleCategory::Model => {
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
            "Code changed since the lockfile or base revision. signature-changed, label-modified, and verifier-modified are errors; needs-lock and invariant-changed are warnings. verifier-modified, label-modified, and needs-lock cannot be waived: intentional changes require architect review and `ael lock`."
        }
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
    fn doc_reference_empty_index_is_compact_and_complete() {
        let report = doc_reference(&[], false).expect("empty doc index");
        assert!(report.topics.is_empty());
        assert!(!report.full);
        assert_eq!(report.sections.len(), 1);
        assert_eq!(report.sections[0].kind, "index");

        let md = report.render_markdown();
        assert!(
            md.len() < 2 * 1024,
            "expected compact doc index < 2 KB, got {} bytes",
            md.len()
        );
        for needle in [
            "`overview`",
            "`authoring`",
            "`workflow`",
            "`kcl.mod`",
            "`schema`",
            "`ael`",
            "`ael.ref`",
            "`ael.impl`",
            "`ael.change`",
            "`packs.security`",
            "`rules`",
            "`model`",
            "`arch`",
            "`security`",
            "`bind`",
            "`drift`",
            "`lint`",
            "ael doc authoring",
            "ael doc Component impl.Bind kcl.mod",
            "ael doc arch/forbidden-dep",
            "--full",
        ] {
            assert!(md.contains(needle), "doc index missing `{needle}`:\n{md}");
        }
    }

    #[test]
    fn doc_reference_rejects_command_names_and_the_cli_only_commands_topic() {
        for topic in [
            "map", "contract", "inspect", "history", "scan", "check", "diff", "lock", "init",
            "hook", "mcp", "serve", "commands",
        ] {
            let err = doc_reference(&[topic.to_owned()], false)
                .expect_err("command names are not engine doc topics");
            assert!(
                matches!(&err, EngineError::UnknownTopic(t) if t == topic),
                "unexpected error for `{topic}`: {err}"
            );
        }
        let index = doc_reference(&[], false)
            .expect("doc index")
            .render_markdown();
        assert!(!index.contains("`commands`"), "{index}");
    }

    #[test]
    fn languages_topic_lists_every_language_with_its_notes() {
        let report = doc_reference(&["languages".to_owned()], false).expect("languages topic");
        assert_eq!(report.sections.len(), 1);
        assert_eq!(report.sections[0].topic, "languages");
        assert_eq!(report.sections[0].kind, "languages");
        let md = report.render_markdown();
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
    fn removed_doc_topic_aliases_are_unknown_topics() {
        for alias in [
            "index",
            "brownfield",
            "create",
            "review",
            "kcl_mod",
            "kclmod",
            "manifest",
            "schemas",
            "ontology",
        ] {
            let err = doc_reference(&[alias.to_owned()], false).expect_err(alias);
            assert!(
                matches!(err, EngineError::UnknownTopic(_)),
                "`{alias}` must be an unknown topic, got: {err}"
            );
        }
    }

    #[test]
    fn doc_reference_schema_compact_vs_full() {
        let compact = doc_reference(&["schema".to_owned()], false).expect("compact schema");
        let full = doc_reference(&["schema".to_owned()], true).expect("full schema");

        let compact_md = compact.render_markdown();
        let full_md = full.render_markdown();
        assert!(
            compact_md.len() < full_md.len(),
            "compact schema ({}) should be shorter than full ({})",
            compact_md.len(),
            full_md.len()
        );
        assert!(compact_md.contains("Component"));
        assert!(!compact_md.contains("| Field | Type | Required |"));
        assert!(full_md.contains("| Field | Type | Required |"));
    }

    #[test]
    fn doc_reference_rules_compact_vs_full() {
        let compact = doc_reference(&["rules".to_owned()], false).expect("compact rules");
        let full = doc_reference(&["rules".to_owned()], true).expect("full rules");

        let compact_md = compact.render_markdown();
        let full_md = full.render_markdown();
        assert!(compact_md.contains("| Rule | Category | Severity | Waivable | Statement |"));
        assert!(compact_md.contains("`drift/invariant-changed`"));
        assert!(!compact_md.contains("- **Escalate:**"));
        assert!(full_md.contains("- **Escalate:**"));
        assert!(compact_md.len() < full_md.len());
    }

    #[test]
    fn doc_reference_kcl_mod_and_variadic_topics() {
        let kcl_mod = doc_reference(&["kcl.mod".to_owned()], false).expect("kcl.mod guide");
        assert_eq!(kcl_mod.sections.len(), 1);
        assert_eq!(kcl_mod.sections[0].kind, "guide");
        assert_eq!(kcl_mod.sections[0].topic, "kcl.mod");
        assert!(kcl_mod.render_markdown().contains("[ael]"));

        let multi = doc_reference(
            &[
                "Component".to_owned(),
                "impl.Bind".to_owned(),
                "kcl.mod".to_owned(),
            ],
            false,
        )
        .expect("variadic topics");
        assert_eq!(multi.sections.len(), 3);
        assert_eq!(multi.sections[0].kind, "schema");
        assert_eq!(multi.sections[1].kind, "schema");
        assert_eq!(multi.sections[2].kind, "guide");
        let multi_md = multi.render_markdown();
        assert!(multi_md.contains("Component"));
        assert!(multi_md.contains("impl.Bind") || multi_md.contains("`Bind["));
        assert!(multi_md.contains("src/lib.rs"));
        assert!(
            !multi_md.contains("**Examples:**"),
            "multi-topic lookup without --full should omit multi-line schema examples"
        );

        let multi_full = doc_reference(
            &[
                "Component".to_owned(),
                "impl.Bind".to_owned(),
                "kcl.mod".to_owned(),
            ],
            true,
        )
        .expect("variadic topics with full");
        assert!(multi_full.render_markdown().contains("**Examples:**"));
    }

    #[test]
    fn doc_reference_resolves_rule_slug_category_and_rejects_unknown() {
        let drift_rule =
            doc_reference(&["drift/invariant-changed".to_owned()], false).expect("drift rule");
        assert_eq!(drift_rule.sections.len(), 1);
        assert_eq!(drift_rule.sections[0].kind, "rules");
        assert_eq!(drift_rule.sections[0].topic, "drift/invariant-changed");
        assert!(
            drift_rule
                .render_markdown()
                .contains("drift/invariant-changed")
        );

        let bind_cat = doc_reference(&["bind".to_owned()], false).expect("bind rule category");
        assert_eq!(bind_cat.sections[0].kind, "rules");
        assert!(bind_cat.render_markdown().contains("bind/unowned-file"));

        let bind_schema = doc_reference(&["Bind".to_owned()], false).expect("Bind schema");
        assert_eq!(bind_schema.sections[0].kind, "schema");
        assert!(bind_schema.render_markdown().contains("`Bind["));

        let err = doc_reference(&["does-not-exist".to_owned()], false)
            .expect_err("unknown topic must fail");
        assert!(matches!(err, EngineError::UnknownTopic(_)));
        assert_eq!(err.code(), "invalid_input");
        assert!(
            err.to_string()
                .contains("run 'ael doc' for available topics"),
            "unexpected error: {err}"
        );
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

    #[test]
    fn rule_statements_reach_markdown_and_json() {
        let compact = doc_reference(&["rules".to_owned()], false).expect("compact rules");
        let full = doc_reference(&["rules".to_owned()], true).expect("full rules");
        let single = doc_reference(&["arch/visibility".to_owned()], false).expect("one rule");
        let compact_md = compact.render_markdown();
        let full_md = full.render_markdown();
        for rule in Rule::ALL {
            assert!(
                compact_md.contains(rule.statement()),
                "compact table lacks {rule}"
            );
            assert!(
                full_md.contains(rule.statement()),
                "full reference lacks {rule}"
            );
        }
        assert!(
            single
                .render_markdown()
                .contains(Rule::ArchVisibility.statement())
        );

        let json = serde_json::to_value(&compact).expect("serialize doc report");
        let rules = json["sections"][0]["rules"]["rules"]
            .as_array()
            .expect("structured rules");
        assert_eq!(rules.len(), Rule::ALL.len());
        for (doc, rule) in rules.iter().zip(Rule::ALL) {
            assert_eq!(doc["slug"], rule.as_str());
            assert_eq!(doc["statement"], rule.statement());
        }

        let schema = doc_reference(&["schema".to_owned()], false).expect("schema index");
        let schema_json = serde_json::to_value(&schema).expect("serialize doc report");
        assert!(schema_json["sections"][0].get("rules").is_none());
    }

    #[test]
    fn depth_advisories_follow_the_rules_in_markdown_and_json() {
        let compact = doc_reference(&["rules".to_owned()], false).expect("compact rules");
        let full = doc_reference(&["rules".to_owned()], true).expect("full rules");
        for md in [compact.render_markdown(), full.render_markdown()] {
            let heading = md
                .find("\n## Depth advisories\n")
                .unwrap_or_else(|| panic!("missing depth advisories section:\n{md}"));
            for (slug, statement) in DepthAdvisory::TABLE {
                let line = format!("- `{slug}`: {statement}");
                let at = md
                    .find(&line)
                    .unwrap_or_else(|| panic!("missing `{line}`:\n{md}"));
                assert!(at > heading, "`{slug}` printed before the section heading");
            }
        }

        // ui/src/ael/schema.test.ts reads rule slugs from the first table column.
        let compact_md = compact.render_markdown();
        let row_slugs: Vec<&str> = compact_md
            .lines()
            .filter_map(|line| line.strip_prefix("| `")?.split_once("` |"))
            .map(|(slug, _)| slug)
            .collect();
        let rule_slugs: Vec<&str> = Rule::ALL.iter().map(|rule| rule.as_str()).collect();
        assert_eq!(row_slugs, rule_slugs);

        let json = serde_json::to_value(&compact).expect("serialize doc report");
        let advisories = json["sections"][0]["rules"]["advisories"]
            .as_array()
            .expect("structured advisories");
        let slugs: Vec<&str> = advisories
            .iter()
            .filter_map(|advisory| advisory["slug"].as_str())
            .collect();
        assert_eq!(
            slugs,
            [
                "depth/no-transitions",
                "depth/isolated-phase",
                "depth/catchall-component",
                "depth/unreferenced-config",
                "depth/file-verifier",
                "depth/symbol-in-prose",
                "depth/config-range",
                "depth/prose-density",
                "depth/redundant-purpose",
                "depth/duplicate-claim",
                "depth/unqualified-universal",
                "depth/over-granular-ops"
            ]
        );

        let category = doc_reference(&["drift".to_owned()], false).expect("drift category");
        assert!(!category.render_markdown().contains("## Depth advisories"));
    }

    /// Markdown printed by `ael doc <topic>` (compact) or `ael doc <topic> --full`.
    fn doc_markdown(topic: &str, full: bool) -> String {
        doc_reference(&[topic.to_owned()], full)
            .expect(topic)
            .render_markdown()
    }

    /// Semantic facts documented across agent-facing `ael doc` topics.
    #[test]
    fn doc_topics_preserve_semantic_facts() {
        const FACTS: &[(&str, bool, &str)] = &[
            (
                "schema",
                true,
                "Write `.ael/` as the system is today. Git keeps the history",
            ),
            ("Operation", true, "dense algorithm or numeric kernel"),
            ("Flow", false, "A `ComponentRef` step is not looked inside"),
            (
                "impl.Bind",
                true,
                "their lists are joined and duplicates are dropped",
            ),
            ("impl.Bind", false, "or by its nearest ancestor with `owns`"),
            (
                "impl.Bind",
                false,
                "A label is looked up only in files that are not ignored",
            ),
            ("impl.Symbol", false, "a bare method name never matches"),
            ("impl.Symbol", false, "a file another component owns"),
            ("impl.Label", true, "Changes to comments do not count."),
            (
                "impl.File",
                false,
                "A path or symlink that leaves the repository is rejected.",
            ),
            ("security.Bind", true, "must have the same value"),
            ("security.Bind", true, "takes in untrusted data when"),
            ("security.Bind", false, "Unset means `\"trusted\"`"),
            ("security.Bind", false, "Unset means `\"internal\"`"),
            ("security.Bind", false, "is protected from untrusted writes"),
            ("security.Bind", false, "`preserves` does not"),
        ];

        let mut cache = std::collections::BTreeMap::<(&str, bool), String>::new();
        for &(topic, full, fact) in FACTS {
            let md = cache
                .entry((topic, full))
                .or_insert_with(|| doc_markdown(topic, full));
            assert!(
                md.contains(fact),
                "`ael doc {topic}{}` must say `{fact}`:\n{md}",
                if full { " --full" } else { "" }
            );
        }
    }

    /// The `ael doc languages` section for one language, up to the next heading.
    fn language_section(language: LanguageId) -> String {
        let md = doc_markdown("languages", false);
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
            DepthAdvisory::UnreferencedConfig {
                entity: "config.fixture::size".parse().unwrap(),
            },
            DepthAdvisory::FileVerifier {
                file: "tests/shared.tcl".to_owned(),
                entities: 2,
                sole: 2,
                sole_for: vec![
                    "component.reader".parse().unwrap(),
                    "component.writer".parse().unwrap(),
                ],
                missing_purpose: Vec::new(),
                also_cited_by: Vec::new(),
                claims: Vec::new(),
            },
            DepthAdvisory::SymbolInProse {
                entity: "component.fixture".parse().unwrap(),
                field: "statement".to_owned(),
                symbols: vec!["run_check".to_owned()],
                confidence: Default::default(),
            },
            DepthAdvisory::ConfigRange {
                config: "config.fixture::size".parse().unwrap(),
                value: "2-128".to_owned(),
                locations: vec!["config.fixture::size.values[0]".to_owned()],
            },
            DepthAdvisory::ProseDensity {
                entity: "component.fixture".parse().unwrap(),
                reason: crate::session::ProseDensityReason::LongStatement,
                words: 51,
                clauses: 1,
            },
            DepthAdvisory::RedundantPurpose {
                entity: "component.fixture".parse().unwrap(),
                anchor: "src".into(),
                reason: crate::session::RedundantPurposeReason::Boilerplate,
            },
            DepthAdvisory::DuplicateClaim {
                source: "component.fixture".parse().unwrap(),
                source_field: "statement".into(),
                target: "config.fixture::size".parse().unwrap(),
                overlap_pct: 80,
            },
            DepthAdvisory::UnqualifiedUniversal {
                entity: "operation.fixture::run".parse().unwrap(),
                field: "post[0]".into(),
                keyword: "always".into(),
            },
            DepthAdvisory::OverGranularOps {
                component: "component.fixture".parse().unwrap(),
                operation_count: 5,
                bare_single_symbol_ops: 4,
            },
        ];
        assert_eq!(advisories.len(), DepthAdvisory::TABLE.len());
        for (advisory, (slug, _)) in advisories.iter().zip(DepthAdvisory::TABLE) {
            assert_eq!(advisory.slug(), slug);
            assert!(
                advisory.to_string().starts_with(&format!("{slug}: ")),
                "{advisory}"
            );
        }
    }
}
