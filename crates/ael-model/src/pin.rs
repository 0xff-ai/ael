//! Pure structural pinfile data model (`.ael/ael.pins`).

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_with::{DisplayFromStr, serde_as};

use crate::Graph;
use crate::entity::{Entity, EntityKey, EntityKind, ModelParseError, SymbolRef};

/// Fingerprint algorithms supported by this reader. The wire retains unknown versions
/// so callers can diagnose unsupported pinfiles separately from malformed JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum PinScheme {
    V1 = 1,
    V2 = 2,
}

impl PinScheme {
    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self as u32
    }
}

impl TryFrom<u32> for PinScheme {
    type Error = u32;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            LEGACY_PIN_SCHEME => Ok(Self::V1),
            CURRENT_PIN_SCHEME => Ok(Self::V2),
            unknown => Err(unknown),
        }
    }
}

pub const LEGACY_PIN_SCHEME: u32 = PinScheme::V1.as_u32();
pub const CURRENT_PIN_SCHEME: u32 = PinScheme::V2.as_u32();

const fn default_pin_scheme() -> u32 {
    LEGACY_PIN_SCHEME
}

/// Canonical `.ael/ael.pins` structural fingerprint snapshot (BLAKE3 digests).
#[serde_as]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "WirePinfile")]
pub struct Pinfile {
    pub scheme: u32,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[serde_as(as = "BTreeMap<DisplayFromStr, _>")]
    pub entities: BTreeMap<EntityKey, PinnedEntity>,
    /// Entries read whose entity kind this version of AEL does not have, such as
    /// `constraint.old`. No spec can declare such an entity, so nothing compares the entry with
    /// the code, and writing the pinfile drops it.
    #[serde(skip)]
    pub unknown_entities: BTreeMap<String, PinnedEntity>,
    /// Entities whose pinfile entries carried legacy `"labels"` from removed `impl.Label`
    /// bindings. Writing the pinfile drops them.
    #[serde(skip)]
    pub removed_labels: BTreeSet<EntityKey>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WirePinfile {
    #[serde(default = "default_pin_scheme")]
    scheme: u32,
    #[serde(default)]
    entities: BTreeMap<String, WirePinnedEntity>,
}

fn deserialize_present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<bool, D::Error> {
    let _ = serde::de::IgnoredAny::deserialize(deserializer)?;
    Ok(true)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WirePinnedEntity {
    #[serde(default)]
    signatures: BTreeMap<String, PinnedSignature>,
    #[serde(default)]
    verifier_files: BTreeMap<String, PinnedFile>,
    #[serde(default)]
    verifier_symbols: BTreeMap<String, PinnedSymbol>,
    #[serde(default)]
    signature_bindings: BTreeMap<String, String>,
    #[serde(default)]
    verifier_bindings: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "deserialize_present")]
    labels: bool,
}

fn parse_pin_key(key: &str) -> Result<(&str, &str), ModelParseError> {
    key.split_once('.')
        .filter(|(kind, id)| {
            let mut bytes = kind.bytes();
            !id.is_empty()
                && matches!(bytes.next(), Some(b'a'..=b'z'))
                && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
        .ok_or_else(|| ModelParseError::InvalidEntityKey {
            input: key.to_string(),
            reason: "expected `<kind>.<id>`",
        })
}

impl TryFrom<WirePinfile> for Pinfile {
    type Error = ModelParseError;

    fn try_from(wire: WirePinfile) -> Result<Self, Self::Error> {
        let mut pin = Self::with_scheme(wire.scheme);
        for (
            key,
            WirePinnedEntity {
                signatures,
                verifier_files,
                verifier_symbols,
                signature_bindings,
                verifier_bindings,
                labels,
            },
        ) in wire.entities
        {
            let has_labels = labels;
            let entry = PinnedEntity {
                signatures,
                verifier_files,
                verifier_symbols,
                signature_bindings,
                verifier_bindings,
            };
            let (kind_str, id) = parse_pin_key(&key)?;
            if let Ok(kind) = EntityKind::from_str(kind_str) {
                let entity_key = EntityKey::new(kind, id);
                if has_labels {
                    pin.removed_labels.insert(entity_key.clone());
                }
                if !has_labels || !entry.is_empty() {
                    pin.entities.insert(entity_key, entry);
                }
            } else {
                pin.unknown_entities.insert(key, entry);
            }
        }
        Ok(pin)
    }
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
        Self::with_scheme(CURRENT_PIN_SCHEME)
    }

    #[must_use]
    pub fn is_supported_scheme(scheme: u32) -> bool {
        PinScheme::try_from(scheme).is_ok()
    }

    #[must_use]
    pub const fn with_scheme(scheme: u32) -> Self {
        Self {
            scheme,
            entities: BTreeMap::new(),
            unknown_entities: BTreeMap::new(),
            removed_labels: BTreeSet::new(),
        }
    }

    /// Decode the wire version into a validated [`PinScheme`].
    pub fn pin_scheme(&self) -> Result<PinScheme, u32> {
        PinScheme::try_from(self.scheme)
    }

    /// True when any pinned entry (including entries for removed entity kinds) requires parsing
    /// source ASTs (signatures or verifier symbols).
    #[must_use]
    pub fn requires_source(&self) -> bool {
        self.entities
            .values()
            .chain(self.unknown_entities.values())
            .any(PinnedEntity::requires_source)
    }

    /// Entries keyed by `<owner>::<id>`, the ID that operations and states had before `owner` was a
    /// field, mapped to the key the entity has in `graph`.
    ///
    /// Lists only entities whose current key has no entry of its own.
    #[must_use]
    pub fn owner_qualified_keys(&self, graph: &Graph) -> BTreeMap<EntityKey, EntityKey> {
        graph
            .entities
            .values()
            .filter(|entity| !self.entities.contains_key(&entity.key))
            .filter_map(|entity| {
                let old = legacy_owner_key(entity)?;
                self.entities
                    .contains_key(&old)
                    .then(|| (old, entity.key.clone()))
            })
            .collect()
    }

    /// Look up the pinned entry for `key`, falling back to its legacy `<owner>::<id>` key when
    /// `key` has no entry of its own in `self`.
    #[must_use]
    pub fn entry_for(&self, key: &EntityKey, graph: &Graph) -> Option<&PinnedEntity> {
        self.entities.get(key).or_else(|| {
            let old = legacy_owner_key(graph.entities.get(key)?)?;
            self.entities.get(&old)
        })
    }

    /// Move each entry in `renames` from its old key to its new one, replacing an entry there.
    #[must_use]
    pub fn with_renamed_entities(mut self, renames: &BTreeMap<EntityKey, EntityKey>) -> Self {
        for (old, new) in renames {
            if let Some(entry) = self.entities.remove(old) {
                self.entities.insert(new.clone(), entry);
            }
        }
        self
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
}

/// Pinned BLAKE3 digests for a single AEL entity's `impl.Bind` entries: the signatures of its
/// anchored `code` symbols and its verifiers. Code bodies and `code` files are not pinned.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedEntity {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub signatures: BTreeMap<String, PinnedSignature>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verifier_files: BTreeMap<String, PinnedFile>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verifier_symbols: BTreeMap<String, PinnedSymbol>,
    // A reader without source cannot reconstruct the owning scope or a
    // method's minimum qualifier. Keep the selected keys for file#symbol pins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub signature_bindings: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub verifier_bindings: BTreeMap<String, String>,
}

fn legacy_owner_key(entity: &Entity) -> Option<EntityKey> {
    let owner = entity.owner()?;
    Some(EntityKey::new(
        entity.key.kind,
        format!("{}::{}", owner.key().id, entity.key.id),
    ))
}

impl PinnedEntity {
    /// True when this entry pins AST symbols (signatures or verifier symbols).
    #[must_use]
    pub fn requires_source(&self) -> bool {
        !self.signatures.is_empty() || !self.verifier_symbols.is_empty()
    }

    /// File pinned for the `code` anchor `symbol`, or `None` unless exactly one signature has
    /// that name.
    #[must_use]
    pub fn code_file(&self, symbol: &SymbolRef) -> Option<&str> {
        if let Some(key) = self.signature_bindings.get(&symbol.name) {
            return Some(&self.signatures.get(key)?.file);
        }
        let files = self.signatures.iter().map(|(name, pin)| (name, &pin.file));
        only_match(symbol, files)
    }

    /// File pinned for the verifier `symbol`, or `None` unless exactly one verifier symbol has
    /// that name.
    #[must_use]
    pub fn verifier_file(&self, symbol: &SymbolRef) -> Option<&str> {
        if let Some(key) = self.verifier_bindings.get(&symbol.name) {
            return Some(&self.verifier_symbols.get(key)?.file);
        }
        let files = self
            .verifier_symbols
            .iter()
            .map(|(name, pin)| (name, &pin.file));
        only_match(symbol, files)
    }

    /// True iff this entity has no pinned signatures or verifiers.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.signatures.is_empty()
            && self.verifier_files.is_empty()
            && self.verifier_symbols.is_empty()
    }
}

fn only_match<'a>(
    symbol: &SymbolRef,
    files: impl Iterator<Item = (&'a String, &'a String)>,
) -> Option<&'a str> {
    let mut matches = files.filter(|(key, file)| {
        !key.strip_prefix(file.as_str())
            .is_some_and(|s| s.starts_with('#'))
            && symbol.matches_canonical(key)
    });
    match (matches.next(), matches.next()) {
        (Some((_, file)), None) => Some(file),
        _ => None,
    }
}

/// Pinned BLAKE3 file content digest for an `impl.File(...)` verifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedFile {
    pub content_hash: String,
}

/// Pinned BLAKE3 signature digest for an anchored `code` `impl.Symbol(...)` entry, keyed by
/// canonical AST symbol name (file#symbol when namespaces span files).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinnedSignature {
    /// Scheme-1 header of a contract, for distinguishing member-only drift.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_hash: Option<String>,
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_hash: Option<String>,
    /// Header text the hash was taken from, kept so a later check can say how the call contract
    /// changed. It explains drift and never attests to it, so equality ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_text: Option<String>,
}

impl PartialEq for PinnedSignature {
    fn eq(&self, other: &Self) -> bool {
        let Self {
            header_hash,
            file,
            signature_hash,
            signature_text: _,
        } = self;
        *header_hash == other.header_hash
            && *file == other.file
            && *signature_hash == other.signature_hash
    }
}

impl Eq for PinnedSignature {}

/// Pinned BLAKE3 signature and AST body token digests for an `impl.Symbol(...)` verifier,
/// keyed by the same full name as a signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedSymbol {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_hash: Option<String>,
}
