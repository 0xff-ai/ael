//! Where a `code` symbol is looked up, and which names AEL proposes for a symbol.

use ael_ast::SymbolIndex;
use ael_engine::{
    AnchorResolution, AnchorResolutionStatus, AnchorScanOptions, AnchorScanReport, BoundWorkspace,
    ContextOptions, Engine,
};
use ael_model::{Entity, EntityKey, EntityKind, Graph, Rule, SymbolRef};
use ael_testkit::TestRepo;
use serde_json::json;

use crate::{bind_code, bind_symbols, entity, graph, open_engine};

fn index(files: &[(&str, &str)]) -> SymbolIndex {
    let mut index = ael_langs::builtins().new_index();
    for (file, source) in files {
        index.insert(file, source);
    }
    index
}

fn component(id: &str) -> Entity {
    entity(json!({"kind": "component", "id": id, "statement": "Fixture component."}))
}

fn operation_key() -> EntityKey {
    EntityKey::new(EntityKind::Operation, "run")
}

/// Component `a` owns `src/a/**`, `b` owns `src/b/**`, and operation `run` anchors `symbol`.
fn two_components(symbol: &str) -> Graph {
    graph(
        vec![
            component("a"),
            component("b"),
            entity(json!({
                "kind": "operation", "id": "run", "statement": "Runs.",
                "owner": {"kind": "component", "id": "a"}
            })),
        ],
        vec![
            bind_code("a", &["src/a/**"]),
            bind_code("b", &["src/b/**"]),
            bind_symbols(EntityKind::Operation, "run", &[symbol]),
        ],
    )
}

/// The file `symbol` resolves to for `run`, or the broken-anchor message.
fn anchor(files: &[(&str, &str)], symbol: &str) -> Result<String, String> {
    let index = index(files);
    let graph = two_components(symbol);
    let bound = BoundWorkspace::in_memory(&graph, &index);
    let resolution = bound
        .resolve_symbol_for(&operation_key(), &SymbolRef::new(symbol))
        .0;
    let diagnostics = bound.verify_anchors();
    let broken = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.rule == Rule::BindBrokenAnchor);
    match (resolution, broken) {
        (AnchorResolution::Unique(span), None) => Ok(span.file.to_string()),
        (AnchorResolution::Missing | AnchorResolution::Ambiguous, Some(diagnostic)) => {
            Err(diagnostic.message.clone())
        }
        (resolution, broken) => panic!("{resolution:?} disagrees with {broken:?}"),
    }
}

#[test]
fn a_match_in_the_components_own_files_wins_over_matches_elsewhere() {
    let files = [
        ("src/a/io.rs", "pub fn go() {}"),
        ("src/b/io.rs", "pub fn go() {}"),
        ("src/b/net.rs", "pub fn go() {}"),
    ];
    assert_eq!(anchor(&files, "go").as_deref(), Ok("src/a/io.rs"));
    // A longer name reaches past the component's own `go`.
    assert_eq!(anchor(&files, "net::go").as_deref(), Ok("src/b/net.rs"));

    // Two matches in the component's own files stay ambiguous among themselves.
    let own = [
        ("src/a/io.rs", "pub fn go() {}"),
        ("src/a/net.rs", "pub fn go() {}"),
        ("src/b/io.rs", "pub fn go() {}"),
    ];
    let message = anchor(&own, "go").unwrap_err();
    assert!(message.contains("src/a/io.rs:1") && message.contains("src/a/net.rs:1"));
    assert!(!message.contains("src/b/io.rs"), "{message}");
}

#[test]
fn a_unique_production_match_elsewhere_resolves() {
    let files = [
        ("src/a/io.rs", "pub fn other() {}"),
        ("src/b/io.rs", "pub fn go() {}"),
        ("src/b/net.rs", "#[cfg(test)]\nmod tests { fn go() {} }"),
    ];
    assert_eq!(anchor(&files, "go").as_deref(), Ok("src/b/io.rs"));

    // Test code outside the component is not a candidate, even as the only match.
    let test_only = [files[0], files[2]];
    let message = anchor(&test_only, "go").unwrap_err();
    assert!(message.contains("matches no declaration"), "{message}");
}

#[test]
fn several_matches_elsewhere_are_listed_with_no_preferred_fix() {
    let files = [
        ("src/a/io.rs", "pub fn other() {}"),
        ("src/b/io.rs", "pub fn go() {}"),
        ("src/b/net.rs", "pub fn go() {}"),
    ];
    let message = anchor(&files, "go").unwrap_err();
    for candidate in [
        r#"`impl.Symbol("io::go")` (src/b/io.rs:1)"#,
        r#"`impl.Symbol("net::go")` (src/b/net.rs:1)"#,
    ] {
        assert!(message.contains(candidate), "{message}");
    }
    assert!(!message.contains("fix:"), "{message}");

    // The leaf exists under two modules, neither of them the one written.
    let message = anchor(&files, "gone::go").unwrap_err();
    assert!(message.contains("matches no declaration"), "{message}");
    assert!(message.contains(r#"near: impl.Symbol("io::go"), impl.Symbol("net::go")"#));
    assert!(!message.contains("fix:"), "{message}");
}

#[test]
fn a_declaration_no_name_can_tell_apart_is_listed_with_its_file() {
    // The module path drops the extension, and the path of the outer `cli/io.rs` is a suffix of the
    // inner one.
    for (files, unnameable, nameable) in [
        (
            [
                ("src/b/io.c", "int go(void) { return 0; }"),
                ("src/b/io.h", "static inline int go(void) { return 1; }"),
            ],
            &["src/b/io.c", "src/b/io.h"][..],
            None,
        ),
        (
            [
                ("src/b/view.ts", "export function go() {}"),
                ("src/b/view.tsx", "export function go() {}"),
            ],
            &["src/b/view.ts", "src/b/view.tsx"][..],
            None,
        ),
        (
            [
                ("cli/io.py", "def go(): pass"),
                ("tools/cli/io.py", "def go(): pass"),
            ],
            &["cli/io.py"][..],
            Some(r#"`impl.Symbol("tools::cli::io::go")` (tools/cli/io.py:1)"#),
        ),
    ] {
        let [first, second] = files;
        let files = [
            ("src/a/io.rs", "pub fn other() {}"),
            ("src/b/other.rs", "pub fn another() {}"),
            first,
            second,
        ];
        let message = anchor(&files, "go").unwrap_err();
        assert!(message.contains("is ambiguous across"), "{message}");
        for file in unnameable {
            let entry = format!(
                r#"({file}:1, no name is unique to it, bind `impl.File("{file}")` instead)"#
            );
            assert!(message.contains(&entry), "{message}");
        }
        assert!(
            nameable.is_none_or(|name| message.contains(name)),
            "{message}"
        );
        assert!(!message.contains("fix:"), "{message}");
    }

    // A prototype gives way to the one definition, so the pair needs no longer name.
    let prototype = [
        ("src/a/io.rs", "pub fn other() {}"),
        ("src/b/io.h", "int go(void);"),
        ("src/b/io.c", "int go(void) { return 0; }"),
    ];
    assert_eq!(anchor(&prototype, "go").as_deref(), Ok("src/b/io.c"));
}

#[test]
fn a_missing_symbol_stays_with_the_file_it_was_pinned_in() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .write_fixture(
            r#"
                //- .ael/system.k
                ael.Component("a") { title = "A", statement = "Owns a.", binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
                ael.Operation("run") {
                    owner = ref.Component("a")
                    title = "Run"
                    statement = "Runs."
                    binds = [impl.Bind {code = [impl.Symbol("go")], verifiers = [impl.Symbol("goes")]}]
                }

                //- src/io.rs
                pub fn go() {}
                pub fn other() {}

                //- tests/io.rs
                #[test]
                fn goes() {}
            "#,
        );
    let mut engine = open_engine(&repo);
    let bound_to = |engine: &mut Engine, file: &str| -> Vec<String> {
        let envelope = engine
            .context(&[file.to_owned()], &ContextOptions::default())
            .unwrap();
        let roots = envelope.roots.iter().map(ToString::to_string);
        roots
            .filter(|root| root.starts_with("operation."))
            .collect()
    };
    let verifier_file = |engine: &mut Engine| {
        let [contract] = crate::index_config::contracts(engine, ["tests/io.rs"]);
        contract
            .verifiers
            .first()
            .and_then(|verifier| verifier.file.clone())
    };
    engine.pin().unwrap();

    repo.write("src/io.rs", "pub fn other() {}\n")
        .write("tests/io.rs", "#[test]\nfn stays() {}\n");
    let mut engine = open_engine(&repo);
    for file in ["src/io.rs", "tests/io.rs"] {
        assert_eq!(bound_to(&mut engine, file), ["operation.run"], "{file}");
    }
    assert_eq!(verifier_file(&mut engine).as_deref(), Some("tests/io.rs"));

    // Without pins nothing says where the symbols were.
    std::fs::remove_file(repo.path(".ael/ael.pins")).unwrap();
    let mut engine = open_engine(&repo);
    for file in ["src/io.rs", "tests/io.rs"] {
        assert!(bound_to(&mut engine, file).is_empty(), "{file}");
    }
    assert_eq!(verifier_file(&mut engine), None);
}

fn scan(repo: &TestRepo, name: &str) -> AnchorScanReport {
    open_engine(repo)
        .scan_anchors_report(&AnchorScanOptions {
            match_name: Some(name.to_owned()),
            exact: true,
            internal: true,
            ..AnchorScanOptions::default()
        })
        .unwrap()
}

#[test]
fn suggestions_use_the_shortest_unique_suffix_also_in_flat_namespaces() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .write(
            "src/wal.c",
            "static void init(void) {}\nvoid append(void) {}\n",
        )
        .write("src/pager.c", "static void init(void) {}\n")
        .write("src/a/io.c", "void go(void) {}\n")
        .write("src/b/io.c", "void go(void) {}\n");
    for (name, want) in [
        ("append", &[("src/wal.c", r#"impl.Symbol("append")"#)][..]),
        (
            "init",
            &[
                ("src/pager.c", r#"impl.Symbol("pager::init")"#),
                ("src/wal.c", r#"impl.Symbol("wal::init")"#),
            ],
        ),
        (
            "go",
            &[
                ("src/a/io.c", r#"impl.Symbol("a::io::go")"#),
                ("src/b/io.c", r#"impl.Symbol("b::io::go")"#),
            ],
        ),
    ] {
        let report = scan(&repo, name);
        let rows: Vec<_> = report
            .declarations
            .items
            .iter()
            .map(|row| (row.file.as_str(), row.recipe.as_deref().unwrap()))
            .collect();
        assert_eq!(rows, want, "{name}");
        let status = if want.len() == 1 {
            AnchorResolutionStatus::Unique
        } else {
            AnchorResolutionStatus::Ambiguous
        };
        assert!(
            report
                .declarations
                .items
                .iter()
                .all(|row| row.resolution_status == status)
        );
    }
}

#[test]
fn an_anchor_in_another_components_file_reports_the_owner_and_changes_no_ownership() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("demo", &[])
        .write_fixture(
            r#"
                //- .ael/system.k
                ael.Component("a") { title = "A", statement = "Owns a.", binds = [impl.Bind {code = [impl.Glob("src/a/**")]}] }
                ael.Component("b") { title = "B", statement = "Owns b.", binds = [impl.Bind {code = [impl.Glob("src/b/**")]}] }
                ael.Operation("run") { owner = ref.Component("a"), title = "Run", statement = "Runs.", binds = [impl.Bind {code = [impl.Symbol("go")]}] }
                ael.Operation("stop") {
                    owner = ref.Component("a")
                    title = "Stop"
                    statement = "Stops."
                    binds = [impl.Bind {code = [impl.Symbol("halt")]}]
                }

                //- src/a/io.rs
                pub fn halt() {}

                //- src/b/io.rs
                pub fn go() {}
            "#,
        );
    let mut engine = open_engine(&repo);
    let [contract] = crate::index_config::contracts(&mut engine, ["src/b/io.rs"]);
    let owners: Vec<_> = contract.owners.iter().map(|owner| &owner.entity).collect();
    assert_eq!(owners, ["component.b"]);
    assert_eq!(contract.anchors[0].entities, ["operation.run"]);

    let envelope = engine
        .context(&["component.a".to_owned()], &ContextOptions::default())
        .unwrap();
    let foreign: Vec<_> = envelope
        .resolved_anchors
        .iter()
        .map(|anchor| {
            let owners: Vec<_> = anchor
                .foreign_owners
                .iter()
                .map(EntityKey::to_string)
                .collect();
            (anchor.anchor.as_str(), owners)
        })
        .collect();
    assert_eq!(
        foreign,
        [("go", vec!["component.b".to_owned()]), ("halt", vec![])]
    );
}

#[test]
fn scoped_and_verification_lookups_filter_ineligible_matches_before_package_aliases() {
    let mut idx = index(&[
        (
            "src/a/pkg.rs",
            "#[cfg(test)]\nmod t { fn helper() {} }\n#[cfg(test)]\npub fn Target() {}\n",
        ),
        ("src/b/other.rs", "pub fn helper() {}\n"),
        ("internal/impl.go", "package pkg\nfunc Target() {}\n"),
    ]);
    // A non-test callable inside a TypeScript test-path file enters `self.verification` with
    // `is_verifier_eligible() == false`, so without pre-filtering in `resolve_where` it would
    // shadow the Go package alias `pkg::Check` below.
    idx.insert_test("tests/pkg.ts", "function Check() {}\n");
    idx.insert_test("internal/impl_test.go", "package pkg\nfunc Check() {}\n");

    let owned = std::collections::BTreeSet::from(["src/a/pkg.rs".to_owned()]);
    let empty = std::collections::BTreeSet::new();
    let only = |spans: Vec<&ael_ast::SymbolSpan>| {
        assert_eq!(spans.len(), 1, "{spans:?}");
        spans[0].file.to_string()
    };
    // Prove the shadowing scenario is non-vacuous before asserting the filtered result.
    let unfiltered = idx.resolve_verification_target_in(None, "pkg::Check");
    assert_eq!(unfiltered.len(), 1, "{unfiltered:?}");
    assert_eq!(unfiltered[0].file.as_str(), "tests/pkg.ts");
    assert!(!unfiltered[0].is_verifier_eligible());

    assert_eq!(
        only(idx.resolve_verification_targets("pkg::Check")),
        "internal/impl_test.go"
    );

    // `#[cfg(test)]` helpers are excluded in owned, file-scoped, and empty scopes and never
    // shadow production declarations or package aliases.
    assert_eq!(
        only(idx.resolve_scoped_in(&owned, "helper")),
        "src/b/other.rs"
    );
    assert_eq!(
        only(idx.resolve_scoped_in(&empty, "helper")),
        "src/b/other.rs"
    );
    assert!(idx.resolve_scoped(&owned, "src/a/pkg.rs#helper").is_empty());
    assert_eq!(
        only(idx.resolve_scoped_in(&empty, "pkg::Target")),
        "internal/impl.go"
    );
}

#[test]
fn component_symbol_ambiguity_requires_qualification_while_operation_uses_owned_tier() {
    let idx = index(&[
        (
            "src/a/io.rs",
            "pub fn run() {}\n#[cfg(test)]\nmod t { fn helper() {} }\n",
        ),
        ("src/b/io.rs", "pub fn run() {}\npub fn helper() {}\n"),
    ]);
    let g = graph(
        vec![
            component("a"),
            component("b"),
            entity(
                json!({"kind": "operation", "id": "op", "statement": "R.", "owner": {"kind": "component", "id": "a"}}),
            ),
        ],
        vec![
            crate::impl_bind(EntityKind::Component, "a", &["src/a/**"], &["run"]),
            bind_code("b", &["src/b/**"]),
            bind_symbols(EntityKind::Operation, "op", &["run", "helper"]),
        ],
    );
    let bound = BoundWorkspace::in_memory(&g, &idx);
    assert!(matches!(
        bound
            .resolve_symbol_for(
                &EntityKey::new(EntityKind::Component, "a"),
                &SymbolRef::new("run")
            )
            .0,
        AnchorResolution::Ambiguous
    ));
    let diags = bound.verify_anchors();
    let [broken] = diags.as_slice() else {
        panic!("{diags:?}");
    };
    assert_eq!(broken.rule, Rule::BindBrokenAnchor);
    assert_eq!(broken.entity.as_ref().unwrap().to_string(), "component.a");
    let m = &broken.message;
    assert!(
        !m.contains(r#"impl.Symbol("run")"#)
            && m.contains(r#"impl.Symbol("a::io::run")"#)
            && m.contains(r#"impl.Symbol("b::io::run")"#),
        "{m}"
    );
}
