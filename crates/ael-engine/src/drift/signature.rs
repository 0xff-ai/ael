//! Before and after evidence for signature drift, read from the base index.

use std::collections::BTreeMap;

use ael_ast::{SignatureMode, SymbolIndex, SymbolSpan};
use ael_model::PinnedSignature;
use itertools::Itertools as _;
use serde::{Deserialize, Serialize};

use crate::drift::pin::signature_hash;

/// A changed signature as declared in the base and in the compared source.
///
/// `before` and `after` are whitespace-normalized headers. They are equal when only the body of a
/// contract (a trait, interface or type alias) changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SignatureDiff {
    pub before: String,
    pub after: String,
    /// Sorted names of the contract members that were added, removed or redeclared. Empty when
    /// the language pack does not index them, as for TypeScript interfaces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<String>,
}

impl SignatureDiff {
    /// Compare two declarations, each with the index that holds its members. Returns `None` when
    /// either has no signature header.
    pub(super) fn between(
        (before_index, before): (&SymbolIndex, &SymbolSpan),
        (after_index, after): (&SymbolIndex, &SymbolSpan),
    ) -> Option<Self> {
        let members = if after.signature_mode() == Some(SignatureMode::Contract) {
            changed_members(
                &member_signatures(before_index, before),
                &member_signatures(after_index, after),
            )
        } else {
            Vec::new()
        };
        Some(Self {
            before: before.signature()?.to_owned(),
            after: after.signature()?.to_owned(),
            members,
        })
    }

    /// Compare the declaration that `pinned` was taken from with `after`.
    ///
    /// Returns `None` unless `base` declares `name` in the pinned file with the pinned hash under
    /// `scheme`, so the evidence never describes a version other than the pinned one.
    pub(super) fn from_pin(
        base: &SymbolIndex,
        scheme: u32,
        (name, pinned): (&str, &PinnedSignature),
        (after_index, after): (&SymbolIndex, &SymbolSpan),
    ) -> Option<Self> {
        let hash = pinned.signature_hash.as_ref()?;
        let before = base.file(&pinned.file).iter().find(|span| {
            span.canonical_name() == name && signature_hash(span, scheme).as_ref() == Some(hash)
        })?;
        Self::between((base, before), (after_index, after))
    }
}

/// Continuation lines for a diagnostic whose first line names the changed symbol.
impl std::fmt::Display for SignatureDiff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let header_changed = self.before != self.after;
        if header_changed {
            write!(f, "\n    was `{}`\n    now `{}`", self.before, self.after)?;
        }
        if !self.members.is_empty() {
            let names = self.members.iter().map(|name| format!("`{name}`"));
            write!(f, "\n    changed members: {}", names.format(", "))?;
        } else if !header_changed {
            write!(
                f,
                "\n    `{}` kept its header; its body changed",
                self.after
            )?;
        }
        Ok(())
    }
}

/// Signature hashes of each member declared inside `container`, sorted so overloads compare as a
/// multiset.
type MemberSignatures<'a> = BTreeMap<&'a str, Vec<Option<String>>>;

fn member_signatures<'a>(index: &'a SymbolIndex, container: &SymbolSpan) -> MemberSignatures<'a> {
    let mut members = MemberSignatures::new();
    for span in index.file(container.file.as_str()) {
        if span.as_decl().is_some() && container.contains_member(span) {
            members
                .entry(span.name.as_str())
                .or_default()
                .push(signature_hash(span, ael_model::CURRENT_PIN_SCHEME));
        }
    }
    for hashes in members.values_mut() {
        hashes.sort_unstable();
    }
    members
}

fn changed_members(before: &MemberSignatures<'_>, after: &MemberSignatures<'_>) -> Vec<String> {
    before
        .keys()
        .chain(after.keys())
        .filter(|name| before.get(*name) != after.get(*name))
        .map(|name| (*name).to_owned())
        .sorted_unstable()
        .dedup()
        .collect()
}
