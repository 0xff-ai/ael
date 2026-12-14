//! Data identities are scoped by base schema, including for repository-local subclasses.

use std::collections::BTreeSet;

use super::RuleRunner;
use crate::{Diagnostic, PackId, Rule};

impl RuleRunner<'_> {
    pub(crate) fn check_data(&mut self) {
        let records = self
            .graph
            .pack_records
            .iter()
            .filter(|r| r.pack == PackId::Data);
        let mut identities = BTreeSet::new();
        for record in records.clone() {
            if let Some(id) = record.id.as_deref()
                && !identities.insert((record.base_schema.as_str(), id))
            {
                self.diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecDuplicateId,
                        format!("duplicate {} `{id}`", record.base_schema),
                    )
                    .with_loc(record.loc.clone()),
                );
            }
        }

        for record in records {
            let mut unresolved = |field: &str, target: String| {
                self.diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecUnresolvedRef,
                        format!("{}.{} references missing {target}", record.schema, field),
                    )
                    .with_loc(record.loc.clone()),
                );
            };
            for (field, targets) in &record.refs {
                for target in targets {
                    if !self.graph.entities.contains_key(target) {
                        unresolved(field, target.to_string());
                    }
                }
            }
            let fields: &[&str] = match record.base_schema.as_str() {
                "data.Representation" => &["entity"],
                "data.Relationship" => &["from", "to"],
                "data.Bind" => &["inputs", "outputs"],
                _ => continue,
            };
            for &field in fields {
                let Some(value) = record.fields.get(field) else {
                    continue;
                };
                let refs = value
                    .as_array()
                    .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
                for reference in refs {
                    let kind = reference["kind"].as_str().expect("typed data reference");
                    let id = reference["id"].as_str().expect("data reference id");
                    if !identities.contains(&(kind, id)) {
                        unresolved(field, format!("{kind} `{id}`"));
                    }
                }
            }
        }
    }
}
