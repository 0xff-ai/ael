use std::collections::{BTreeMap, BTreeSet};

use super::join_items;
use ael_engine::{EditContract, EditContractBatch, EditContractItem};
use ael_model::views::CorpusStatus;
use ael_model::views::contract::OwnershipOutcome;
use ael_model::views::{OwnerRef, ScopeLevel, ScopedRuleDto};
use askama::Template;
use itertools::Itertools as _;

#[must_use]
pub fn contract(batch: &EditContractBatch, full: bool) -> String {
    let body = join_items(batch.items.iter().map(|entry| match entry {
        EditContractItem::Ok { file, contract } => item(contract, file, full),
        EditContractItem::Error { file, error } => {
            format!("# Edit contract: {file}\n\n> {}", error.message)
        }
    }));
    if batch.corpus_status == CorpusStatus::Partial {
        format!(
            "> Warning: partial spec compilation; rules from unhealthy directories may be missing.\n\n{body}"
        )
    } else {
        body
    }
}

#[must_use]
fn item(contract: &EditContract, file: &str, full: bool) -> String {
    let owners: Vec<_> = contract
        .owners
        .iter()
        .filter(|owner| owner.primary)
        .collect();
    let (mut local, mut component) = (Section::default(), Section::default());
    for rule in contract.invariants.iter().chain(&contract.constraints) {
        match rule.scope {
            ScopeLevel::Binding | ScopeLevel::Symbol => local.rules.push(rule),
            ScopeLevel::Component | ScopeLevel::Ancestor => component.rules.push(rule),
        }
    }

    // A shared test belongs in the more specific section, with all claims and purposes intact.
    let mut tests = BTreeMap::new();
    for (direct, entries) in [
        (true, &contract.verifiers),
        (false, &contract.component_verifiers),
    ] {
        for v in entries {
            let key = (&v.kind, &v.target, v.file.as_deref(), v.line);
            let test = tests.entry(key).or_insert_with(Evidence::default);
            test.direct |= direct;
            test.claims.insert(&v.entity);
            test.purposes.extend(v.purpose.as_deref());
        }
    }
    for ((_, target, path, line), test) in tests {
        let section = if test.direct {
            &mut local
        } else {
            &mut component
        };
        let location = match (path, line) {
            (Some(path), Some(line)) if target.starts_with(&format!("{path}#")) => {
                format!(" L{line}")
            }
            (Some(path), Some(line)) => format!(" (`{path}:{line}`)"),
            (Some(path), None) if path != target => format!(" (`{path}`)"),
            _ => String::new(),
        };
        let mut label = format!("`{target}`{location}");
        if !test.purposes.is_empty() {
            label.push_str(&format!(" ({})", test.purposes.iter().join(" ")));
        }
        section
            .tests
            .entry(test.claims.iter().join(", "))
            .or_default()
            .push(label);
    }
    let mut forbids = BTreeMap::new();
    for rule in &contract.forbids {
        let mut label = format!("`{}`", rule.target);
        if rule.allow_explicit_type_only_imports {
            label.push_str(" (allows explicit type-only imports/exports)");
        }
        if full || owners.len() > 1 {
            label.push_str(&format!(" (by {})", rule.declared_by));
        }
        if let Some(reason) = &rule.reason {
            label.push_str(&format!(" — {reason}"));
        }
        forbids
            .entry(rule.per.join(", "))
            .or_insert_with(Vec::new)
            .push(label);
    }
    ContractTemplate {
        file,
        full,
        contract,
        owners,
        local,
        component,
        forbids,
    }
    .render()
    .expect("rendering edit contract to String is infallible")
}

#[derive(Template)]
#[template(path = "contract.md", escape = "none")]
struct ContractTemplate<'a> {
    file: &'a str,
    full: bool,
    contract: &'a EditContract,
    owners: Vec<&'a OwnerRef>,
    local: Section<'a>,
    component: Section<'a>,
    forbids: BTreeMap<String, Vec<String>>,
}

#[derive(Default)]
struct Section<'a> {
    rules: Vec<&'a ScopedRuleDto>,
    tests: BTreeMap<String, Vec<String>>,
}

#[derive(Default)]
struct Evidence<'a> {
    direct: bool,
    claims: BTreeSet<&'a str>,
    purposes: BTreeSet<&'a str>,
}

impl ContractTemplate<'_> {
    fn owner_label(&self) -> &'static str {
        match self.contract.ownership {
            OwnershipOutcome::UnownedWillFail => "unowned",
            OwnershipOutcome::Ignored => "ignored",
            OwnershipOutcome::Test | OwnershipOutcome::Irrelevant | OwnershipOutcome::NonSource => {
                "ownership not required"
            }
            OwnershipOutcome::Directory => "no matching owner",
            OwnershipOutcome::SourceUnavailable => "source unavailable",
            OwnershipOutcome::Owned => unreachable!("owned paths have a primary owner"),
        }
    }

    fn cue(&self, id: &str) -> String {
        let gaps = self
            .contract
            .unverified_gaps
            .iter()
            .filter(|gap| gap.entity == id)
            .map(|gap| gap.reason.as_str())
            .join("; ");
        if !gaps.is_empty() {
            format!(" [gap: {gaps}]")
        } else if self
            .contract
            .verifiers
            .iter()
            .chain(&self.contract.component_verifiers)
            .any(|v| v.entity == id)
        {
            String::new()
        } else {
            " [no bound verifier]".to_owned()
        }
    }

    fn listed(&self, id: &str) -> bool {
        self.contract.operations.contains_key(id)
            || self
                .local
                .rules
                .iter()
                .chain(&self.component.rules)
                .any(|r| r.entity == id)
    }
}

fn anchor_range([start, end]: &[usize; 2]) -> String {
    if *start == 0 {
        "unresolved".into()
    } else {
        format!("L{start}-{end}")
    }
}
