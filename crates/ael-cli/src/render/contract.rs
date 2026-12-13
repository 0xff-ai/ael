use super::join_items;
use ael_engine::contract::{
    EditContract, EditContractBatch, EditContractItem, FileKind, ScopeLevel,
};
use ael_engine::map::CorpusStatus;
use askama::Template;
use itertools::Itertools as _;

#[must_use]
pub fn contract(batch: &EditContractBatch) -> String {
    let body = join_items(batch.items.iter().map(|entry| match entry {
        EditContractItem::Ok { file, contract } => item(contract, file),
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
fn item(contract: &EditContract, file: &str) -> String {
    let owners = contract
        .owners
        .iter()
        .filter(|owner| owner.primary)
        .map(|owner| {
            let location = if owner.glob.is_empty() {
                "anchor binding".to_owned()
            } else {
                format!("`{}`", owner.glob)
            };
            let mut description = format!("owner `{}` ({location})", owner.entity);
            if let Some(parent) = &owner.parent {
                description.push_str(&format!(", child of `{parent}`"));
            }
            description
        })
        .join(" | ");
    let history = contract
        .anchors
        .iter()
        .find(|anchor| anchor.operation.is_some())
        .and_then(|anchor| {
            anchor
                .entities
                .iter()
                .find(|key| key.starts_with("operation."))
        })
        .or_else(|| {
            contract
                .owners
                .iter()
                .find(|owner| owner.primary)
                .map(|owner| &owner.entity)
        })
        .or_else(|| {
            contract
                .anchors
                .first()
                .and_then(|anchor| anchor.entities.first())
        });
    ContractTemplate {
        file,
        contract,
        owners: if owners.is_empty() {
            "unowned"
        } else {
            &owners
        },
        history: history.map(String::as_str),
        also_in_scope: contract.also_in_scope.groups(),
        has_operations: contract
            .anchors
            .iter()
            .any(|anchor| anchor.operation.is_some()),
    }
    .render()
    .expect("rendering edit contract to String is infallible")
}

#[derive(Template)]
#[template(path = "contract.md", escape = "none")]
struct ContractTemplate<'a> {
    file: &'a str,
    contract: &'a EditContract,
    owners: &'a str,
    history: Option<&'a str>,
    also_in_scope: [(&'static str, &'a [String]); 4],
    has_operations: bool,
}
