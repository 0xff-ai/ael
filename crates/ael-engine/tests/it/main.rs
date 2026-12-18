mod assertions;
mod context_history_scan;
mod continuation_commands;
mod drift_change_diff;
mod external_forbids;
mod repo_file_universe;
mod session_and_security;
mod solidity;

use std::collections::BTreeSet;

use ael_engine::{CheckOptions, GitRev};
use ael_model::{CodeRef, Entity, EntityKey, EntityKind, GlobRef, Graph, ImplBinding, SymbolRef};
use ael_testkit::TestRepo;

pub use assertions::{DiagLike, assert_diag, assert_no_rule};

pub fn entity(v: serde_json::Value) -> Entity {
    let mut fields = v.as_object().unwrap().clone();
    fields
        .entry("title")
        .or_insert_with(|| serde_json::json!("Fixture"));
    Entity::from_raw_map(fields).unwrap()
}

pub fn sym_ref(s: &str) -> SymbolRef {
    match s.split_once('#') {
        Some((file, name)) => SymbolRef::in_file(name, file),
        None => SymbolRef::new(s),
    }
}

pub fn empty_bind(kind: EntityKind, id: &str) -> ImplBinding {
    ImplBinding {
        target: EntityKey::new(kind, id),
        owns: Vec::new(),
        packages: None,
        code: Vec::new(),
        verified_by: Vec::new(),
        unverified: Vec::new(),
        loc: None,
    }
}

pub fn impl_bind(kind: EntityKind, id: &str, owns: &[&str], symbols: &[&str]) -> ImplBinding {
    ImplBinding {
        owns: owns.iter().map(|s| GlobRef::new(*s)).collect(),
        code: symbols
            .iter()
            .map(|s| CodeRef::Symbol(sym_ref(s)))
            .collect(),
        ..empty_bind(kind, id)
    }
}

pub fn bind_owns(id: &str, owns: &[&str]) -> ImplBinding {
    impl_bind(EntityKind::Component, id, owns, &[])
}

pub fn bind_symbols(kind: EntityKind, id: &str, symbols: &[&str]) -> ImplBinding {
    impl_bind(kind, id, &[], symbols)
}

/// Build a graph from entities and `impl.Bind` overlays, with no security bindings or packs.
pub fn graph(entities: Vec<Entity>, binds: Vec<ImplBinding>) -> Graph {
    Graph::build_with_overlays(entities, binds, Vec::new(), BTreeSet::new(), Vec::new())
}

pub fn write_minimal_workspace(repo: &TestRepo) {
    repo.with_kcl_mod("repo", &[])
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Fixture", statement = "Core service."
}

ael.Operation(ref.component("core"), "run") {
    title = "Fixture", statement = "Run primary logic."
}

impl.Bind(ref.component("core")) {
    owns = [impl.glob("src/**")]
}

impl.Bind(ref.component("core").operation("run")) {
    code = [impl.symbol("alpha", file = "src/lib.rs")]
}
"#,
        )
        .write("src/lib.rs", "pub fn alpha() -> i32 { 1 }\n");
}

pub fn strict_opts() -> CheckOptions {
    CheckOptions {
        strict: true,
        ..CheckOptions::default()
    }
}

pub fn frozen_head_opts() -> CheckOptions {
    CheckOptions {
        base: Some(GitRev::head()),
        ..CheckOptions::default()
    }
}

/// Accept `.ael/` changes against the base, as `ael check --allow-spec-edit` does.
pub fn accepted_opts() -> CheckOptions {
    CheckOptions {
        allow_spec_edit: true,
        ..CheckOptions::default()
    }
}

/// Strict check that also accepts `.ael/` changes, as `ael check --strict --allow-spec-edit` does.
pub fn accepted_strict_opts() -> CheckOptions {
    CheckOptions {
        allow_spec_edit: true,
        ..strict_opts()
    }
}
