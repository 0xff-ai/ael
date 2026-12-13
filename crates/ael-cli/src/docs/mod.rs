//! Built-in documentation dispatcher for `ael doc`.

mod commands;
mod handbook;
mod manifest;
#[cfg(test)]
mod tests;

use std::cell::LazyCell;

use ael_engine::reference::{
    self, CompactTemplateState, OntologyReference, RulesReference, rules_reference,
};
use ael_engine::{DocReport, DocSection, EngineError, EngineResult};

pub(crate) fn doc_report(topics: &[String], full: bool) -> EngineResult<DocReport> {
    let ontology: LazyCell<OntologyReference> = LazyCell::new(reference::ontology);
    let mut state = CompactTemplateState::default();
    let mut names = Vec::with_capacity(topics.len());
    let mut resolved = Vec::with_capacity(topics.len());
    for name in topics.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        let topic = Topic::resolve(name, &ontology)?;
        names.push(topic.request_name(name));
        if !full {
            topic.reserve_schemas(&mut state);
        }
        resolved.push(topic);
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
    Languages,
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
            "languages" => return Ok(Self::Languages),
            "kcl.mod" => return Ok(Self::Manifest),
            "schema" => return Ok(Self::Schema),
            "rules" => return Ok(Self::Rules(rules_reference(None)?)),
            _ => {}
        }
        if let Some(markdown) = handbook::chapter(&slug) {
            return Ok(Self::Chapter { slug, markdown });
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
            Self::Languages => section("languages", "languages", reference::render_languages()),
            Self::Manifest => section("kcl.mod", "guide", manifest::render()),
            Self::Chapter { slug, markdown } => section(&slug, "guide", markdown.into()),
            Self::Schema => {
                let markdown = if full {
                    ontology.render_markdown()
                } else {
                    ontology.render_compact_index()
                };
                section("schema", "schema", markdown)
            }
            Self::SchemaItem { name, data } => {
                let markdown = if full {
                    data.render_markdown()
                } else {
                    data.render_compact_templates(ontology, state)
                };
                section(name, "schema", markdown)
            }
            Self::Rules(data) => rules_section("rules", data, !full),
            Self::RuleSelection { name, data } => rules_section(&name, data, false),
        }
    }
}

fn section(topic: &str, kind: &str, markdown: String) -> DocSection {
    DocSection {
        topic: topic.into(),
        kind: kind.into(),
        markdown,
        rules: None,
    }
}

fn rules_section(topic: &str, rules: RulesReference, compact: bool) -> DocSection {
    let markdown = if compact {
        rules.render_compact_table()
    } else {
        rules.render_markdown()
    };
    DocSection {
        rules: Some(rules),
        ..section(topic, "rules", markdown)
    }
}
