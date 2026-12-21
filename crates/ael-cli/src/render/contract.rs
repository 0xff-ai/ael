use std::collections::{BTreeMap, BTreeSet};

use super::join_items;
use ael_engine::{EditContract, EditContractBatch, EditContractItem};
use ael_model::views::CorpusStatus;
use ael_model::views::contract::{OwnershipOutcome, UnverifiedGap};
use ael_model::views::{DecisionRefDto, OperationContractDto};
use ael_model::views::{OwnerRef, ScopeLevel, ScopedRuleDto};
use askama::Template;
use itertools::Itertools as _;

#[must_use]
pub fn contract(batch: &EditContractBatch, full: bool) -> String {
    let contracts: Vec<_> = batch
        .items
        .iter()
        .filter_map(|entry| match entry {
            EditContractItem::Ok { contract, .. } => Some(contract.as_ref()),
            EditContractItem::Error { .. } => None,
        })
        .collect();
    let batched = contracts.len() > 1;
    let mut shared = batched.then(|| sections(&contracts, true, full).0);
    let mut body = join_items(batch.items.iter().map(|entry| match entry {
        EditContractItem::Ok { file, contract } => {
            item(contract, file, full, batched, shared.take())
        }
        EditContractItem::Error { file, error } => {
            format!("# Edit contract: {file}\n\n> {}", error.message)
        }
    }));
    let ids = contracts
        .iter()
        .flat_map(|contract| governing_ids(contract))
        .collect::<BTreeSet<_>>();
    if ids.len() > 8 {
        body.push_str(&format!(
            "\nExpand any of the {} governing IDs above with `ael inspect <id>` (add `--full` for full evidence and rationale).\n",
            ids.len()
        ));
    } else if !ids.is_empty() {
        body.push_str(&format!(
            "\nExpand with `ael inspect --full {}`.\n",
            ids.iter().join(" ")
        ));
    }
    if !contracts.is_empty() {
        body.push_str("\nRun bound tests separately, then `ael check`.\n");
    }
    if batch.corpus_status == CorpusStatus::Partial {
        format!(
            "> Warning: partial spec compilation; rules from unhealthy directories may be missing.\n\n{body}"
        )
    } else {
        body
    }
}

fn governing_ids(c: &EditContract) -> BTreeSet<&str> {
    c.operations
        .keys()
        .map(String::as_str)
        .chain(
            c.requirements
                .iter()
                .chain(&c.invariants)
                .chain(&c.constraints)
                .map(|r| r.entity.as_str()),
        )
        .chain(c.decisions.iter().map(|d| d.entity.as_str()))
        .chain(c.unverified_gaps.iter().map(|g| g.entity.as_str()))
        .chain(
            c.verifiers
                .iter()
                .chain(&c.component_verifiers)
                .map(|v| v.entity.as_str()),
        )
        .collect()
}

fn sections<'a>(
    contracts: &[&'a EditContract],
    combined: bool,
    full: bool,
) -> (Section<'a>, Section<'a>) {
    let (mut local, mut component) = (Section::default(), Section::default());
    let mut tests = BTreeMap::new();
    for contract in contracts {
        local.operations.extend(contract.operations.iter());
        for rule in contract
            .requirements
            .iter()
            .chain(&contract.invariants)
            .chain(&contract.constraints)
        {
            let section =
                if combined || matches!(rule.scope, ScopeLevel::Binding | ScopeLevel::Symbol) {
                    &mut local
                } else {
                    &mut component
                };
            section
                .rules
                .entry(&rule.entity)
                .or_insert_with(|| (rule, BTreeSet::new()))
                .1
                .insert(&rule.via);
        }
        let governing = if combined { &mut local } else { &mut component };
        for decision in &contract.decisions {
            governing
                .decisions
                .entry(&decision.entity)
                .or_insert_with(|| (decision, BTreeSet::new()))
                .1
                .insert(&decision.via);
        }
        for gap in &contract.unverified_gaps {
            governing.gaps.insert((&gap.entity, &gap.reason), gap);
            governing.evidence.insert(&gap.entity);
        }
        for (direct, entries) in [
            (true, &contract.verifiers),
            (false, &contract.component_verifiers),
        ] {
            for v in entries {
                let key = (&v.kind, &v.target, v.file.as_deref(), v.line);
                let test = tests.entry(key).or_insert_with(Evidence::default);
                test.direct |= direct || combined;
                test.claims.insert(&v.entity);
                local.evidence.insert(&v.entity);
                test.purposes.extend(v.purpose.as_deref());
            }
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
        if (full || test.direct) && !test.purposes.is_empty() {
            label.push_str(&format!(" ({})", test.purposes.iter().join(" ")));
        }
        section
            .tests
            .entry(test.claims.iter().join(", "))
            .or_default()
            .push(label);
    }
    (local, component)
}

fn item<'a>(
    contract: &'a EditContract,
    file: &'a str,
    full: bool,
    batched: bool,
    shared: Option<Section<'a>>,
) -> String {
    let owners: Vec<_> = contract
        .owners
        .iter()
        .filter(|owner| owner.primary)
        .collect();
    let (local, component) = if batched {
        Default::default()
    } else {
        sections(&[contract], false, full)
    };
    let references = if batched {
        governing_ids(contract)
    } else {
        BTreeSet::new()
    };
    let mut forbids = BTreeMap::new();
    for rule in &contract.forbids {
        let mut label = format!("`{}`", rule.target);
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
        shared,
        references,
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
    shared: Option<Section<'a>>,
    references: BTreeSet<&'a str>,
    full: bool,
    contract: &'a EditContract,
    owners: Vec<&'a OwnerRef>,
    local: Section<'a>,
    component: Section<'a>,
    forbids: BTreeMap<String, Vec<String>>,
}

#[derive(Default)]
struct Section<'a> {
    rules: BTreeMap<&'a str, (&'a ScopedRuleDto, BTreeSet<&'a str>)>,
    operations: BTreeMap<&'a String, &'a OperationContractDto>,
    decisions: BTreeMap<&'a str, (&'a DecisionRefDto, BTreeSet<&'a str>)>,
    gaps: BTreeMap<(&'a str, &'a str), &'a UnverifiedGap>,
    tests: BTreeMap<String, Vec<String>>,
    evidence: BTreeSet<&'a str>,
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

    fn cue(&self, id: &str) -> &'static str {
        if self
            .shared
            .iter()
            .chain([&self.local, &self.component])
            .any(|section| section.evidence.contains(id))
        {
            ""
        } else {
            " [no bound verifier]"
        }
    }
}

fn anchor_range([start, end]: &[usize; 2]) -> String {
    if *start == 0 {
        "unresolved".into()
    } else {
        format!("L{start}-{end}")
    }
}
