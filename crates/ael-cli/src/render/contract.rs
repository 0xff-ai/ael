use super::join_items;
use ael_engine::contract::{
    BoundVerifierDto, EditContract, EditContractBatch, EditContractItem, FileKind, OwnerRef,
    ScopedRuleDto,
};
use ael_engine::map::CorpusStatus;
use askama::Template;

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
    let history = contract
        .operations
        .keys()
        .next()
        .or_else(|| owners.first().map(|owner| &owner.entity))
        .or_else(|| {
            contract
                .anchors
                .first()
                .and_then(|anchor| anchor.entities.first())
        });
    ContractTemplate {
        file,
        full,
        verifiers: if contract.verifiers.is_empty() {
            &contract.component_verifiers
        } else {
            &contract.verifiers
        },
        rules: [
            ("Invariants", &contract.invariants),
            ("Constraints", &contract.constraints),
        ],
        contract,
        owners,
        history: history.map(String::as_str),
        also_in_scope: contract.also_in_scope.groups(),
    }
    .render()
    .expect("rendering edit contract to String is infallible")
}

#[derive(Template)]
#[template(path = "contract.md", escape = "none")]
struct ContractTemplate<'a> {
    file: &'a str,
    full: bool,
    verifiers: &'a [BoundVerifierDto],
    rules: [(&'static str, &'a [ScopedRuleDto]); 2],
    contract: &'a EditContract,
    owners: Vec<&'a OwnerRef>,
    history: Option<&'a str>,
    also_in_scope: [(&'static str, &'a [String]); 4],
}

fn anchor_range([start, end]: &[usize; 2]) -> String {
    if *start == 0 {
        "unresolved".into()
    } else {
        format!("L{start}-{end}")
    }
}
