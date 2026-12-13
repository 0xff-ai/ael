//! Review whole-file evidence without treating a resolved path as an executed assertion.

use std::collections::BTreeMap;
use std::fmt;

use ael_model::views::one_line;
use ael_model::{
    ConfigGateSpec, EdgeRel, Entity, EntityKey, EntityKind, Graph, ParsedBound, VerifierRef,
};
use itertools::Itertools as _;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::DepthAdvisory;
use crate::render::{format_bound_inline, format_config_gates};

/// A requirement, constraint or invariant supported only by this file. The purposes
/// describe what the author says the file checks. AEL does not infer that from source.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FileClaim {
    pub entity: EntityKey,
    pub statement: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<EntityKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<ConfigGateSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumes: Vec<EntityKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bounds: Vec<ParsedBound>,
    pub purposes: Vec<String>,
}

impl FileClaim {
    fn new(graph: &Graph, entity: &Entity, purposes: Vec<&str>) -> Self {
        let targets = |rel| {
            graph
                .outgoing(&entity.key)
                .iter()
                .filter(|edge| edge.rel == rel)
                .map(|edge| edge.dst.clone())
                .collect()
        };
        Self {
            entity: entity.key.clone(),
            statement: entity.statement.clone(),
            description: entity.description.clone(),
            scope: targets(EdgeRel::Scope),
            when: graph.entity_config_gates(&entity.key),
            assumes: targets(EdgeRel::Assumes),
            bounds: graph.bounds_for_entity(&entity.key),
            purposes: purposes.into_iter().map(str::to_owned).collect(),
        }
    }
}

impl fmt::Display for FileClaim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} — {}", self.entity, one_line(&self.statement))?;
        if let Some(description) = &self.description {
            write!(f, " {}", one_line(description))?;
        }
        if !self.scope.is_empty() {
            write!(f, "\n      scope {}", self.scope.iter().format(", "))?;
        }
        if !self.when.is_empty() {
            write!(f, "\n      when {}", format_config_gates(&self.when))?;
        }
        if !self.assumes.is_empty() {
            write!(f, "\n      assumes {}", self.assumes.iter().format(", "))?;
        }
        for bound in &self.bounds {
            write!(f, "\n      bound {}", format_bound_inline(bound, false))?;
        }
        for purpose in &self.purposes {
            write!(f, "\n      purpose — {}", one_line(purpose))?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Evidence {
    entities: usize,
    sole_for: Vec<EntityKey>,
    missing_purpose: Vec<EntityKey>,
    claims: Vec<FileClaim>,
}

pub(super) fn collect(graph: &Graph) -> Vec<DepthAdvisory> {
    let mut files = BTreeMap::<&str, Evidence>::new();
    for (key, entity) in &graph.entities {
        let refs = graph.verifier_refs(key);
        // Several cases in one file are still a single source of evidence.
        let mut cases = BTreeMap::<&str, Vec<&str>>::new();
        for verifier in refs {
            if let VerifierRef::File(file) = verifier {
                let purposes = cases.entry(&file.path).or_default();
                if let Some(text) = file.purpose.as_deref().filter(|s| !s.trim().is_empty()) {
                    purposes.push(text);
                }
            }
        }
        let sole = cases.len() == 1 && refs.iter().all(|v| matches!(v, VerifierRef::File(_)));
        for (file, purposes) in cases {
            let evidence = files.entry(file).or_default();
            evidence.entities += 1;
            if sole {
                evidence.sole_for.push(key.clone());
            }
            if purposes.is_empty() {
                evidence.missing_purpose.push(key.clone());
            } else if sole
                && matches!(
                    key.kind,
                    EntityKind::Requirement | EntityKind::Invariant | EntityKind::Constraint
                )
            {
                evidence
                    .claims
                    .push(FileClaim::new(graph, entity, purposes));
            }
        }
    }

    files
        .into_iter()
        .filter(|(_, e)| {
            e.sole_for.len() > 1 || !e.missing_purpose.is_empty() || !e.claims.is_empty()
        })
        .sorted_by_key(|(_, e)| std::cmp::Reverse((e.sole_for.len(), e.missing_purpose.len())))
        .map(|(file, e)| DepthAdvisory::FileVerifier {
            file: file.to_owned(),
            entities: e.entities,
            sole: e.sole_for.len(),
            sole_for: e.sole_for,
            missing_purpose: e.missing_purpose,
            claims: e.claims,
        })
        .collect()
}
