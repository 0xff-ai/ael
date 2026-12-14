//! Pure structural pinfile data model (`.ael/ael.pins`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_with::{DisplayFromStr, serde_as};

use crate::entity::EntityKey;

/// Canonical `.ael/ael.pins` structural fingerprint snapshot (BLAKE3 digests).
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pinfile {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub entities: BTreeMap<EntityKey, PinnedEntity>,
}

impl Default for Pinfile {
    fn default() -> Self {
        Self::new()
    }
}

impl Pinfile {
    /// Construct an empty pinfile.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entities: BTreeMap::new(),
        }
    }

    /// Total number of pinned `code` symbol signatures across all entities.
    #[must_use]
    pub fn total_signatures(&self) -> usize {
        self.entities.values().map(|e| e.signatures.len()).sum()
    }

    /// Total number of pinned verifiers (`verifier_symbols` + `verifier_files`).
    #[must_use]
    pub fn total_verifiers(&self) -> usize {
        self.entities
            .values()
            .map(|e| e.verifier_symbols.len() + e.verifier_files.len())
            .sum()
    }

    /// Total number of pinned `@ael-label` anchors across all entities.
    #[must_use]
    pub fn total_labels(&self) -> usize {
        self.entities.values().map(|e| e.labels.len()).sum()
    }
}

/// Pinned BLAKE3 digests for a single AEL entity's `impl.Bind` entries: the signatures of its
/// anchored `code` symbols, its verifiers, and its `@ael-label` sections. Code bodies and `code`
/// files are not pinned.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedEntity {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub signatures: BTreeMap<String, PinnedSignature>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verifier_files: BTreeMap<String, PinnedFile>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verifier_symbols: BTreeMap<String, PinnedSymbol>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, PinnedLabel>,
}

impl PinnedEntity {
    /// True iff this entity has no pinned signatures, verifiers, or labels.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.signatures.is_empty()
            && self.verifier_files.is_empty()
            && self.verifier_symbols.is_empty()
            && self.labels.is_empty()
    }
}

/// Pinned BLAKE3 file content digest for an `impl.file(...)` verifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedFile {
    pub content_hash: String,
}

/// Pinned BLAKE3 signature digest for an anchored `code` `impl.symbol(...)` entry, keyed by
/// canonical AST symbol name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedSignature {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_hash: Option<String>,
}

/// Pinned BLAKE3 signature and AST body token digests for an `impl.symbol(...)` verifier,
/// keyed by canonical AST symbol name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedSymbol {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_hash: Option<String>,
}

/// Pinned `@ael-label` BLAKE3 AST scope hash multiset (sorted) for an `impl.label(...)` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedLabel {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope_hashes: Vec<String>,
}
