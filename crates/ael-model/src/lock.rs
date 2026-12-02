//! Pure structural lockfile data model (`.ael/ael.lock`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_with::{DisplayFromStr, serde_as};

use crate::entity::EntityKey;

/// Canonical `.ael/ael.lock` structural fingerprint snapshot (BLAKE3 digests).
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lockfile {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub entities: BTreeMap<EntityKey, LockedEntity>,
}

impl Default for Lockfile {
    fn default() -> Self {
        Self::new()
    }
}

impl Lockfile {
    /// Construct an empty lockfile.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entities: BTreeMap::new(),
        }
    }

    /// Total number of locked `code` symbol signatures across all entities.
    #[must_use]
    pub fn total_signatures(&self) -> usize {
        self.entities.values().map(|e| e.signatures.len()).sum()
    }

    /// Total number of locked verifiers (`verifier_symbols` + `verifier_files`).
    #[must_use]
    pub fn total_verifiers(&self) -> usize {
        self.entities
            .values()
            .map(|e| e.verifier_symbols.len() + e.verifier_files.len())
            .sum()
    }

    /// Total number of locked `@ael-label` anchors across all entities.
    #[must_use]
    pub fn total_labels(&self) -> usize {
        self.entities.values().map(|e| e.labels.len()).sum()
    }
}

/// Locked BLAKE3 digests for a single AEL entity's `impl.Bind` entries: the signatures of its
/// anchored `code` symbols, its verifiers, and its `@ael-label` sections. Code bodies and `code`
/// files are not locked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedEntity {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub signatures: BTreeMap<String, LockedSignature>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verifier_files: BTreeMap<String, LockedFile>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verifier_symbols: BTreeMap<String, LockedSymbol>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, LockedLabel>,
}

impl LockedEntity {
    /// True iff this entity has no locked signatures, verifiers, or labels.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.signatures.is_empty()
            && self.verifier_files.is_empty()
            && self.verifier_symbols.is_empty()
            && self.labels.is_empty()
    }
}

/// Locked BLAKE3 file content digest for an `impl.file(...)` verifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedFile {
    pub content_hash: String,
}

/// Locked BLAKE3 signature digest for an anchored `code` `impl.symbol(...)` entry, keyed by
/// canonical AST symbol name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedSignature {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_hash: Option<String>,
}

/// Locked BLAKE3 signature and AST body token digests for an `impl.symbol(...)` verifier,
/// keyed by canonical AST symbol name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedSymbol {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_hash: Option<String>,
}

/// Locked `@ael-label` BLAKE3 AST scope hash multiset (sorted) for an `impl.label(...)` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedLabel {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope_hashes: Vec<String>,
}
