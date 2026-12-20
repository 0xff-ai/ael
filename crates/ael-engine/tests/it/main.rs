macro_rules! fixture {
    ($repo:expr, $($path:expr => $body:expr),+ $(,)?) => {
        $( $repo.write($path, $body); )+
    };
}

mod assertions;
mod context_history_scan;
mod continuation_commands;
mod drift_change_diff;
mod external_forbids;
mod index_config;
mod phase0_corpus;
mod pin_scheme;
mod repo_file_universe;
mod session_and_security;
mod solidity;
mod source_set_git;
mod stateful_engine;
mod symbol_roles;

use std::collections::BTreeSet;

use ael_engine::{CheckOptions, GitRev};
use ael_model::{CodeRef, Entity, EntityKey, EntityKind, GlobRef, Graph, ImplBinding, SymbolRef};
use ael_testkit::TestRepo;

pub use assertions::{DiagLike, assert_diag, assert_no_rule};

fn open_engine(repo: &TestRepo) -> ael_engine::Engine {
    ael_engine::Engine::new(ael_engine::EngineConfig::new(repo.root())).unwrap()
}

pub fn fixture_repo(rel: &str) -> TestRepo {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel);
    let repo = TestRepo::new();
    repo.copy_dir(&dir);
    repo
}

fn snapshots(head: GitRev) -> [ael_engine::DiffTarget; 2] {
    use ael_engine::DiffTarget;
    [DiffTarget::Worktree, DiffTarget::Revision(head)]
}

fn snapshot_diffs(
    engine: &mut ael_engine::Engine,
    base: &GitRev,
    head: GitRev,
) -> [ael_engine::DiffReport; 2] {
    snapshots(head).map(|target| engine.diff(base, &target).unwrap())
}

fn assert_rejected_manifests(
    repo: &mut TestRepo,
    base: &GitRev,
    files: &[&str],
) -> ael_engine::Engine {
    use ael_model::{Rule, Severity};
    let mut engine = open_engine(repo);
    let head = GitRev::parse(repo.commit("invalid manifests")).unwrap();
    let report = engine.check(&accepted_opts()).unwrap();
    let diffs = snapshot_diffs(&mut engine, base, head);
    for file in files {
        let path = std::path::Path::new(file);
        let matches = |rule, loc: &Option<ael_model::SourceLoc>| {
            rule == Rule::IndexManifestRejected && loc.as_ref().is_some_and(|l| l.file == path)
        };
        let mut warnings = report
            .diagnostics()
            .iter()
            .filter(|d| matches(d.rule, &d.loc));
        assert_eq!(warnings.next().unwrap().severity, Severity::Warning);
        assert!(warnings.next().is_none(), "{file}");
        for diff in &diffs {
            assert_eq!(
                diff.drift_findings
                    .iter()
                    .filter(|d| matches(d.rule, &d.loc))
                    .count(),
                1,
                "{file}"
            );
        }
    }
    engine
}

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
