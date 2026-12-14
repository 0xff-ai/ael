//! Ontology-to-Rust parity tests: inspects the live parsed [`ael_kcl::OntologyReference`]
//! (backed by embedded `schema/ael/**/*.k` and `schema/packs/**/*.k`) and verifies that all
//! 13 core entity schemas, their declared field names, and every string-union type alias / inline
//! discriminator match `ael-model`'s typed structs and enums.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::str::FromStr;

use ael_kcl::{ONTOLOGY_FILES, PACK_FILES, load_ontology_reference};
use ael_model::entity::{DataCardinality, DataFormat, DataLayer};
use ael_model::{
    AssumptionStatus, BoundOp, ConcurrencyModel, Confidentiality, ConfigTiming, ConstraintCategory,
    DataIntegrity, Effect, EntityKind, FlowMode, InvariantCategory, Mechanism, Persistence,
    Privilege, StateAccess, StateForm, TradeoffDirection, VariantArray as _, VerifierKind,
    Visibility, WorkItemKind, WorkPriority, WorkStatus,
};
use walkdir::WalkDir;

fn ontology_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("schema")
        .canonicalize()
        .expect("canonicalize schema/")
}

/// Parse a formatted KCL string-literal or string-literal union type (`"a" | "b"`) into variants.
fn parse_string_union(ty: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for part in ty.split(" | ") {
        let inner = part.trim().strip_prefix('"')?.strip_suffix('"')?;
        let mut chars = inner.chars().peekable();
        let mut unescaped = String::with_capacity(inner.len());
        while let Some(ch) = chars.next() {
            if ch == '\\' && chars.peek() == Some(&'"') {
                chars.next();
                unescaped.push('"');
            } else if ch == '"' {
                return None;
            } else {
                unescaped.push(ch);
            }
        }
        out.push(unescaped);
    }
    (!out.is_empty()).then_some(out)
}

fn assert_enum_parity<T>(label: &str, kcl_variants: &[String], expected_rust_variants: &[T])
where
    T: Copy + Eq + Ord + std::fmt::Debug + FromStr + std::fmt::Display,
    <T as FromStr>::Err: std::fmt::Display,
{
    let kcl_set: BTreeSet<&str> = kcl_variants.iter().map(String::as_str).collect();
    assert_eq!(
        kcl_set.len(),
        kcl_variants.len(),
        "{label}: duplicate variant in ontology KCL: {kcl_variants:?}"
    );

    let mut parsed = BTreeSet::new();
    for raw in kcl_variants {
        let val = T::from_str(raw)
            .unwrap_or_else(|e| panic!("{label}: ael-model missing ontology variant `{raw}`: {e}"));
        parsed.insert(val);
    }

    let rust_set: BTreeSet<T> = expected_rust_variants.iter().copied().collect();
    assert_eq!(
        parsed, rust_set,
        "{label}: mismatch between ontology variants {kcl_variants:?} and ael-model enum {rust_set:?}"
    );
}

#[test]
fn embedded_ontology_and_pack_files_match_disk() {
    let ael_dir = ontology_root().join("ael");
    let mut on_disk = BTreeSet::new();
    for entry in WalkDir::new(&ael_dir).sort_by_file_name() {
        let path = entry.expect("entry").into_path();
        if path.is_file() {
            let rel = path
                .strip_prefix(&ael_dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            on_disk.insert(rel);
        }
    }
    let embedded: BTreeSet<String> = ONTOLOGY_FILES
        .iter()
        .map(|(name, _)| (*name).to_string())
        .collect();
    assert_eq!(
        embedded, on_disk,
        "ONTOLOGY_FILES must match schema/ael/ directory contents"
    );

    let packs_dir = ontology_root().join("packs");
    let mut packs_on_disk = BTreeSet::new();
    for entry in WalkDir::new(&packs_dir).sort_by_file_name() {
        let path = entry.expect("entry").into_path();
        if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("k") {
            let rel = path
                .strip_prefix(&packs_dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            packs_on_disk.insert(rel);
        }
    }
    let embedded_packs: BTreeSet<String> = PACK_FILES
        .iter()
        .map(|(_, rel, _)| (*rel).to_string())
        .collect();
    assert_eq!(
        embedded_packs, packs_on_disk,
        "PACK_FILES must match schema/packs/**/*.k contents"
    );
}

#[test]
fn all_13_entity_schemas_overlays_and_helpers_match_ael_model() {
    let reference = load_ontology_reference();
    let mut core_schemas: BTreeMap<EntityKind, Vec<&str>> = BTreeMap::new();

    for module in &reference.modules {
        for schema in &module.schemas {
            let parent_leaf = schema.parent.as_deref().and_then(|p| p.rsplit('.').next());
            if parent_leaf == Some("Entity") {
                let non_kind: Vec<&str> = schema
                    .fields
                    .iter()
                    .map(|f| f.name.as_str())
                    .filter(|a| *a != "kind" && *a != "id")
                    .collect();
                let kind = EntityKind::from_schema_name(&schema.name).unwrap_or_else(|| {
                    panic!("unknown Entity subclass `{}` in ontology", schema.name)
                });
                assert!(
                    core_schemas.insert(kind, non_kind).is_none(),
                    "duplicate core schema for {kind}"
                );
            }
        }
    }

    // Exact 13 core entity schemas and their field names.
    assert_eq!(
        core_schemas.len(),
        EntityKind::ALL.len(),
        "expected exactly {} core Entity schemas",
        EntityKind::ALL.len()
    );
    for kind in EntityKind::ALL {
        let kcl_fields = core_schemas
            .get(&kind)
            .unwrap_or_else(|| panic!("missing core schema for {kind}"));
        assert_eq!(
            kcl_fields.as_slice(),
            kind.known_fields(),
            "field list mismatch for core schema `{kind}`"
        );
    }
}

#[test]
fn all_ontology_string_unions_match_ael_model_enums() {
    let reference = load_ontology_reference();

    let mut named_unions: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for module in &reference.modules {
        for alias in &module.type_aliases {
            if let Some(variants) = parse_string_union(&alias.definition) {
                named_unions.insert(alias.name.as_str(), variants);
            }
        }
    }

    let mut checked: BTreeSet<&str> = BTreeSet::new();
    macro_rules! check_named {
        ($label:literal, $variants:expr) => {{
            assert!(checked.insert($label), "duplicate check for {}", $label);
            let kcl_variants = named_unions.get($label).unwrap_or_else(|| {
                panic!(
                    "missing string-union type alias `{}` in schema/**/*.k",
                    $label
                )
            });
            assert_enum_parity($label, kcl_variants, $variants);
        }};
    }

    check_named!("EntityKind", &EntityKind::ALL);
    check_named!("BoundOp", BoundOp::VARIANTS);
    check_named!("ConstraintCategory", ConstraintCategory::VARIANTS);
    check_named!("InvariantCategory", InvariantCategory::VARIANTS);
    check_named!("Visibility", Visibility::VARIANTS);
    check_named!("Privilege", Privilege::VARIANTS);
    check_named!("DataIntegrity", DataIntegrity::VARIANTS);
    check_named!("Confidentiality", Confidentiality::VARIANTS);
    check_named!("Mechanism", Mechanism::VARIANTS);
    check_named!("StateForm", StateForm::VARIANTS);
    check_named!("Persistence", Persistence::VARIANTS);
    check_named!("StateAccess", StateAccess::VARIANTS);
    check_named!("ConcurrencyModel", ConcurrencyModel::VARIANTS);
    check_named!("Effect", Effect::VARIANTS);
    check_named!("FlowMode", FlowMode::VARIANTS);
    check_named!("ConfigTiming", ConfigTiming::VARIANTS);
    check_named!("TradeoffDirection", TradeoffDirection::VARIANTS);
    check_named!("AssumptionStatus", AssumptionStatus::VARIANTS);
    check_named!("WorkPriority", WorkPriority::VARIANTS);
    check_named!("WorkStatus", WorkStatus::VARIANTS);
    check_named!("WorkItemKind", WorkItemKind::VARIANTS);
    check_named!("Format", DataFormat::VARIANTS);
    check_named!("Layer", DataLayer::VARIANTS);
    check_named!("Cardinality", DataCardinality::VARIANTS);

    let actual_named: BTreeSet<&str> = named_unions.keys().copied().collect();
    assert_eq!(
        checked, actual_named,
        "unexpected or missing string-union type alias in schema/**/*.k"
    );

    let impl_mod = reference
        .modules
        .iter()
        .find(|m| m.module == "ael.impl")
        .expect("missing `ael.impl` module in ontology reference");
    let check_kinds: Vec<String> = ["Symbol", "Label", "File"]
        .into_iter()
        .flat_map(|schema_name| {
            let schema = impl_mod
                .schemas
                .iter()
                .find(|s| s.name == schema_name)
                .unwrap_or_else(|| panic!("missing `ael.impl.{schema_name}` schema"));
            let kind_field = schema
                .fields
                .iter()
                .find(|f| f.name == "kind")
                .unwrap_or_else(|| panic!("missing `ael.impl.{schema_name}.kind` field"));
            parse_string_union(&kind_field.ty).unwrap_or_else(|| {
                panic!(
                    "`ael.impl.{schema_name}.kind` type `{}` is not a string literal union",
                    kind_field.ty
                )
            })
        })
        .collect();
    assert_enum_parity("VerifierKind", &check_kinds, VerifierKind::VARIANTS);
}
