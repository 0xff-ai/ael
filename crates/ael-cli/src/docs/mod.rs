//! Built-in documentation dispatcher for `ael doc`.

mod commands;
mod handbook;
mod manifest;
#[cfg(test)]
mod tests;

use std::cell::LazyCell;

use ael_engine::reference::{
    self, CompactTemplateState, DepthAdvisoryDoc, LanguagesReference, OntologyReference,
    PacksReference, RulesReference, languages_reference, packs_reference, rules_reference,
};
use ael_engine::vet::DepthAdvisory;
use ael_engine::{DocReport, DocSection, EngineError, EngineResult};

pub(crate) fn doc_report(topics: &[String], full: bool) -> EngineResult<DocReport> {
    let ontology: LazyCell<OntologyReference> = LazyCell::new(reference::ontology);
    let mut state = CompactTemplateState::default();
    let trimmed: Vec<&str> = topics
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    let mut names = Vec::with_capacity(trimmed.len());
    let mut resolved = Vec::with_capacity(trimmed.len());
    let mut idx = 0;
    while idx < trimmed.len() {
        let name = trimmed[idx];
        let lower = name.to_ascii_lowercase();
        let next = trimmed.get(idx + 1).copied();
        if lower == "languages"
            && let Some(lang) = next.and_then(reference::resolve_language)
        {
            let data = languages_reference(Some(lang.as_str()))?;
            let slug = format!("languages/{}", lang.as_str());
            names.push(slug.clone());
            resolved.push(Topic::Languages { slug, data });
            idx += 2;
            continue;
        }
        if lower == "packs"
            && let Some(pack) = next.and_then(reference::resolve_pack)
        {
            let data = packs_reference(Some(pack.as_ref()), &ontology)?;
            let slug = format!("packs/{}", pack.as_ref());
            names.push(slug.clone());
            resolved.push(Topic::Packs { slug, data });
            idx += 2;
            continue;
        }
        let topic = Topic::resolve(name, &ontology)?;
        names.push(topic.request_name(name));
        if !full {
            topic.reserve_schemas(&mut state);
        }
        resolved.push(topic);
        idx += 1;
    }
    if resolved.is_empty() {
        resolved.push(Topic::Index);
    }
    let sections = resolved
        .into_iter()
        .map(|topic| topic.render(full, &ontology, &mut state))
        .collect();
    Ok(DocReport {
        topics: names,
        full,
        sections,
    })
}

enum Topic<'a> {
    Index,
    Commands,
    Languages {
        slug: String,
        data: LanguagesReference,
    },
    Packs {
        slug: String,
        data: PacksReference,
    },
    Manifest,
    Chapter {
        slug: String,
        markdown: &'static str,
    },
    Schema,
    SchemaItem {
        name: &'a str,
        data: OntologyReference,
    },
    Rules(RulesReference),
    RuleSelection {
        name: String,
        data: RulesReference,
    },
}

impl<'a> Topic<'a> {
    fn resolve(name: &'a str, ontology: &LazyCell<OntologyReference>) -> EngineResult<Self> {
        let slug = name.to_ascii_lowercase();
        match slug.as_str() {
            "commands" => return Ok(Self::Commands),
            "languages" => {
                return Ok(Self::Languages {
                    slug: "languages".into(),
                    data: languages_reference(None)?,
                });
            }
            "packs" => {
                return Ok(Self::Packs {
                    slug: "packs".into(),
                    data: packs_reference(None, ontology)?,
                });
            }
            "kcl.mod" => return Ok(Self::Manifest),
            "schema" => return Ok(Self::Schema),
            "rules" => return Ok(Self::Rules(rules_reference(None)?)),
            _ => {}
        }
        if let Some(lang) = slug.strip_prefix("languages/") {
            let data = languages_reference(Some(lang))?;
            let id = data.languages[0].id.clone();
            return Ok(Self::Languages {
                slug: format!("languages/{id}"),
                data,
            });
        }
        if let Some(pack) = slug.strip_prefix("packs/") {
            let data = packs_reference(Some(pack), ontology)?;
            let id = data.packs[0].id.clone();
            return Ok(Self::Packs {
                slug: format!("packs/{id}"),
                data,
            });
        }
        if let Some(markdown) = handbook::chapter(&slug) {
            return Ok(Self::Chapter { slug, markdown });
        }
        if let Some(statement) = advisory(&slug) {
            let data = RulesReference {
                rules: Vec::new(),
                advisories: vec![DepthAdvisoryDoc {
                    slug: slug.clone(),
                    statement: statement.into(),
                }],
            };
            return Ok(Self::RuleSelection { name: slug, data });
        }
        // Exact schema spelling wins over case-insensitive categories (Bind vs bind).
        if let Ok(data) = rules_reference(Some(name))
            && !(name.starts_with(char::is_uppercase)
                && ontology
                    .modules
                    .iter()
                    .any(|m| m.schemas.iter().any(|s| s.name == name)))
        {
            let name = match data.rules.as_slice() {
                [rule] => rule.slug.clone(),
                _ => slug,
            };
            return Ok(Self::RuleSelection { name, data });
        }
        let data = ontology
            .filter(name)
            .ok_or_else(|| EngineError::UnknownTopic(name.into()))?;
        Ok(Self::SchemaItem { name, data })
    }

    // The JSON report preserves request spelling except for the commands topic.
    fn request_name(&self, input: &str) -> String {
        match self {
            Self::Commands => "commands".into(),
            _ => input.into(),
        }
    }

    // A later explicit request must prevent an earlier template from inlining that schema.
    fn reserve_schemas(&self, state: &mut CompactTemplateState) {
        if let Self::SchemaItem { data, .. } = self {
            for module in &data.modules {
                state
                    .rendered_schemas
                    .extend(module.schemas.iter().map(|s| s.name.clone()));
            }
        }
    }

    fn render(
        self,
        full: bool,
        ontology: &LazyCell<OntologyReference>,
        state: &mut CompactTemplateState,
    ) -> DocSection {
        if !matches!(self, Self::SchemaItem { .. }) {
            state.last_module = None;
        }
        match self {
            Self::Index => section("index", "index", handbook::index()),
            Self::Commands => section("commands", "commands", commands::render_commands_markdown()),
            Self::Languages { slug, data } => {
                let markdown = data.render_markdown();
                DocSection {
                    languages: Some(data),
                    ..section(&slug, "languages", markdown)
                }
            }
            Self::Packs { slug, data } => {
                let markdown = data.render_markdown(ontology);
                DocSection {
                    packs: Some(data),
                    ..section(&slug, "packs", markdown)
                }
            }
            Self::Manifest => section("kcl.mod", "guide", manifest::render()),
            Self::Chapter { slug, markdown } => section(&slug, "guide", markdown.into()),
            Self::Schema => {
                let markdown = if full {
                    ontology.render_markdown()
                } else {
                    ontology.render_compact_index()
                };
                schema_section("schema", (*ontology).clone(), markdown)
            }
            Self::SchemaItem { name, data } => {
                let markdown = if full {
                    data.render_markdown()
                } else {
                    data.render_compact_templates(ontology, state)
                };
                schema_section(name, data, markdown)
            }
            Self::Rules(data) => rules_section("rules", data, !full),
            Self::RuleSelection { name, data } => rules_section(&name, data, false),
        }
    }
}

fn advisory(slug: &str) -> Option<&'static str> {
    // JSON questions use vet/ for the two state advisories shown under depth/ in Markdown.
    let key = match slug {
        "vet/no-transitions" => "depth/no-transitions",
        "vet/isolated-phase" => "depth/isolated-phase",
        _ => slug,
    };
    Some(match key {
        "vet/missing-file-purpose" => {
            "A whole-file verifier lacks a purpose. Identify the assertion that supports the claim."
        }
        "vet/missing-symbol-purpose" => {
            "A symbol anchor lacks a purpose. Explain which part of the claim the symbol supports."
        }
        "vet/unverified-entity" => {
            "The entity has no bound verifier. Check for a declared gap with `ael vet --section gaps`."
        }
        "vet/unconnected-state" => {
            "The component has operations but no reads, writes, transitions or derivations connect this state."
        }
        "vet/invariant-without-evidence" => {
            "The invariant has neither a bound verifier nor a declared verification gap."
        }
        "vet/unresolved-verifier" => {
            "A bound verifier does not resolve. Run `ael check` to locate the broken binding."
        }
        "vet/unconditioned-config-ref" => {
            "No `when` gate refers to this config. Check which guarantees depend on its value."
        }
        "vet/sole-file-evidence" => {
            "One whole file supplies all evidence for a claim where symbol or label anchors exist, or without a stated purpose. Compare its assertions with `ael vet --section evidence`."
        }
        _ => {
            return DepthAdvisory::TABLE
                .into_iter()
                .find_map(|(name, statement)| (name == key).then_some(statement));
        }
    })
}

fn section(topic: &str, kind: &str, markdown: String) -> DocSection {
    DocSection {
        topic: topic.into(),
        kind: kind.into(),
        markdown,
        rules: None,
        schema: None,
        languages: None,
        packs: None,
    }
}

fn schema_section(topic: &str, schema: OntologyReference, markdown: String) -> DocSection {
    DocSection {
        schema: Some(schema),
        ..section(topic, "schema", markdown)
    }
}

fn rules_section(topic: &str, rules: RulesReference, compact: bool) -> DocSection {
    let markdown = if compact {
        // Keep the registry statements intact in the structured report.
        let mut table = rules.clone();
        for rule in &mut table.rules {
            rule.statement = rule
                .statement
                .trim_start_matches("Fires when ")
                .replace("; it is an error and cannot be waived.", ".")
                .replace("; it is a warning and cannot be waived.", ".")
                .replace("; it is an error until", ". This applies until");
        }
        table.render_compact_table()
    } else {
        rules.render_markdown()
    };
    DocSection {
        rules: Some(rules),
        ..section(topic, "rules", markdown)
    }
}
