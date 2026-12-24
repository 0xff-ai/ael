use std::collections::{BTreeMap, BTreeSet};

use super::join_items;
use ael_engine::{EditContract, EditContractBatch, EditContractItem};
use ael_model::views::CorpusStatus;
use ael_model::views::contract::{OwnershipOutcome, UnverifiedGap};
use ael_model::views::{
    DecisionRefDto, DependencyDto, FileKind, OperationContractDto, OwnerRef, ScopeLevel,
    ScopedRuleDto, TestFileProtectionDto, TestFileProtectionKind,
};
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
    let items_md = join_items(batch.items.iter().map(|entry| match entry {
        EditContractItem::Ok { file, contract } => item(contract, file, full, batched),
        EditContractItem::Error { file, error } => {
            format!("# Edit contract: {file}\n\n> {}", error.message)
        }
    }));
    let mut body = if batched {
        let (shared, _) = sections(&contracts, true, full);
        let rendered = render_section(&shared, &shared.evidence, full, full);
        format!("# Governing entities and evidence{rendered}\n\n{items_md}")
    } else {
        items_md
    };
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
        let mut direct_gap_entities: BTreeSet<&str> = BTreeSet::new();
        direct_gap_entities.extend(contract.operations.keys().map(String::as_str));
        direct_gap_entities.extend(
            contract
                .anchors
                .iter()
                .flat_map(|anchor| anchor.entities.iter().map(String::as_str)),
        );
        direct_gap_entities.extend(contract.verifiers.iter().map(|v| v.entity.as_str()));
        for rule in contract
            .requirements
            .iter()
            .chain(&contract.invariants)
            .chain(&contract.constraints)
        {
            let direct = matches!(rule.scope, ScopeLevel::Binding | ScopeLevel::Symbol);
            if direct {
                direct_gap_entities.insert(&rule.entity);
            }
            let section = if combined || direct {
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
            let direct = direct_gap_entities.contains(gap.entity.as_str());
            let section = if combined || direct {
                &mut local
            } else {
                &mut component
            };
            section
                .gaps
                .entry((&gap.entity, &gap.reason))
                .and_modify(|entry| entry.direct |= direct)
                .or_insert(GapEntry { gap, direct });
            section.evidence.insert(&gap.entity);
        }
        for (direct, entries) in [
            (true, &contract.verifiers),
            (false, &contract.component_verifiers),
        ] {
            for v in entries {
                let key = (&v.kind, &v.target, v.file.as_deref(), v.line);
                let test = tests.entry(key).or_insert_with(Evidence::default);
                test.direct |= direct;
                test.claims.insert(&v.entity);
                local.evidence.insert(&v.entity);
                test.purposes.extend(v.purpose.as_deref());
            }
        }
    }
    for ((_, target, path, line), test) in tests {
        let section = if test.direct || combined {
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

fn render_section(
    section: &Section<'_>,
    evidence: &BTreeSet<&str>,
    full: bool,
    show_gap_reason: bool,
) -> String {
    SectionTemplate {
        section,
        evidence,
        full,
        show_gap_reason,
    }
    .render()
    .expect("rendering contract section to String is infallible")
}

fn item(contract: &EditContract, file: &str, full: bool, batched: bool) -> String {
    let owners: Vec<_> = contract
        .owners
        .iter()
        .filter(|owner| owner.primary)
        .collect();
    let (local_section, component_section, references) = if batched {
        (String::new(), String::new(), governing_ids(contract))
    } else {
        let (local, component) = sections(&[contract], false, full);
        let evidence: BTreeSet<&str> = local
            .evidence
            .iter()
            .chain(&component.evidence)
            .copied()
            .collect();
        (
            render_section(&local, &evidence, full, true),
            render_section(&component, &evidence, full, full),
            BTreeSet::new(),
        )
    };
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
    let compact_plain = !full && contract.owners.len() <= 1;
    let mut dependencies = Vec::new();
    let mut plain_dependencies = Vec::new();
    for dep in &contract.dependencies {
        let plain = dep.usage.via.is_empty()
            && dep.usage.parts.is_empty()
            && dep
                .observed_import_lines
                .as_ref()
                .is_none_or(BTreeSet::is_empty);
        if compact_plain && plain {
            plain_dependencies.push(dep.to.as_str());
        } else {
            dependencies.push(dep);
        }
    }
    ContractTemplate {
        file,
        references,
        full,
        contract,
        owners,
        local_section,
        component_section,
        forbids,
        dependencies,
        plain_dependencies,
        header_note: contract
            .resolution_note
            .as_deref()
            .filter(|_| contract.target_symbol.is_none()),
        test_protection_banner: contract
            .test_protection
            .as_ref()
            .map(test_protection_banner),
    }
    .render()
    .expect("rendering edit contract to String is infallible")
}

fn truncate_list(items: &[String], limit: usize, parenthesized: bool) -> String {
    let shown = items.iter().take(limit).join(", ");
    let more = items.len().saturating_sub(limit);
    if more == 0 {
        shown
    } else if parenthesized {
        format!("{shown} (+{more} more)")
    } else {
        format!("{shown}, +{more} more")
    }
}

fn test_protection_banner(protection: &TestFileProtectionDto) -> String {
    match protection.protection {
        TestFileProtectionKind::WholeFile => {
            let count = protection.whole_file_claims.len();
            let noun = if count == 1 { "claim" } else { "claims" };
            format!(
                "> Test file protection: whole-file verifier (protected by {count} {noun}: {}) — do not edit; add new tests in a separate file.",
                truncate_list(&protection.whole_file_claims, 3, false)
            )
        }
        TestFileProtectionKind::SymbolPinned => format!(
            "> Test file protection: symbol-pinned only (safe to append new tests; keep pinned symbols intact: {}).",
            truncate_list(&protection.pinned_symbols, 4, false)
        ),
        TestFileProtectionKind::Unpinned => {
            "> Test file protection: unpinned (safe to edit or append tests).".to_owned()
        }
    }
}

#[derive(Template)]
#[template(path = "contract_section.md", escape = "none")]
struct SectionTemplate<'a> {
    section: &'a Section<'a>,
    evidence: &'a BTreeSet<&'a str>,
    full: bool,
    show_gap_reason: bool,
}

impl SectionTemplate<'_> {
    fn cue(&self, id: &str) -> &'static str {
        if self.evidence.contains(id) {
            ""
        } else {
            " [no bound verifier]"
        }
    }
}

#[derive(Template)]
#[template(path = "contract.md", escape = "none")]
struct ContractTemplate<'a> {
    file: &'a str,
    references: BTreeSet<&'a str>,
    full: bool,
    contract: &'a EditContract,
    owners: Vec<&'a OwnerRef>,
    local_section: String,
    component_section: String,
    forbids: BTreeMap<String, Vec<String>>,
    dependencies: Vec<&'a DependencyDto>,
    plain_dependencies: Vec<&'a str>,
    header_note: Option<&'a str>,
    test_protection_banner: Option<String>,
}

struct GapEntry<'a> {
    gap: &'a UnverifiedGap,
    direct: bool,
}

#[derive(Default)]
struct Section<'a> {
    rules: BTreeMap<&'a str, (&'a ScopedRuleDto, BTreeSet<&'a str>)>,
    operations: BTreeMap<&'a String, &'a OperationContractDto>,
    decisions: BTreeMap<&'a str, (&'a DecisionRefDto, BTreeSet<&'a str>)>,
    gaps: BTreeMap<(&'a str, &'a str), GapEntry<'a>>,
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

    fn colocated_tests(&self) -> Option<String> {
        if self.contract.tests.is_empty() || (!self.full && self.contract.kind == FileKind::Test) {
            return None;
        }
        Some(if self.full {
            self.contract.tests.join(", ")
        } else {
            truncate_list(&self.contract.tests, 5, true)
        })
    }
}

fn anchor_range([start, end]: &[usize; 2]) -> String {
    if *start == 0 {
        "unresolved".into()
    } else {
        format!("L{start}-{end}")
    }
}
