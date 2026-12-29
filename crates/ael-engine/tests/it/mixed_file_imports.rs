//! Symbol-precise incoming import attribution and mixed-owner outgoing forbidden imports.

use ael_engine::{
    AnchorResolutionStatus, AnchorScanOptions, AnchorTargetStatus, CheckOptions,
    DiffTarget::Worktree, EditContractItem, Engine, GitRev, ImpactFileClass,
    ImpactSymbolChangeKind, ImportEdgeDeclaredStatus, PinnedChangeStatus, RefsDirection,
    RefsScanOptions, ScanOptions,
};
use ael_model::Rule;
use ael_testkit::TestRepo;
use rstest::rstest;

use super::index_config::{configure, contracts};
use crate::{fixture_non_git_repo, open_engine};

fn check_forbidden(repo: &TestRepo) -> Vec<(String, u64, String)> {
    let mut engine: Engine = open_engine(repo);
    let report = engine.check(&CheckOptions::default()).unwrap();
    let mut hits: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|diag| diag.rule == Rule::ArchForbiddenDep)
        .map(|diag| {
            (
                diag.entity
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                diag.loc.as_ref().map_or(0, |loc| loc.line),
                diag.message.clone(),
            )
        })
        .collect();
    hits.sort();
    hits
}

const CONSERVATIVE: &str = "mixed-file conservative attribution";

/// Each fixture has one forbidden import, attributed precisely to one importer and one target.
#[rstest]
// An incoming named import reaches the component that owns the symbol, not every file owner.
#[case::incoming_ts_auth("incoming_named_ts_auth", "caller", "auth")]
#[case::incoming_ts_gateway("incoming_named_ts_gateway", "caller", "gateway")]
#[case::incoming_rust_auth("incoming_named_rust_auth", "caller", "auth")]
#[case::incoming_rust_gateway("incoming_named_rust_gateway", "caller", "gateway")]
#[case::incoming_python_auth("incoming_named_python_auth", "caller", "auth")]
#[case::incoming_python_gateway("incoming_named_python_gateway", "caller", "gateway")]
// An outgoing named import belongs to the component whose symbol uses it.
#[case::outgoing_ts_auth("outgoing_named_ts_auth", "auth", "secret")]
#[case::outgoing_ts_gateway("outgoing_named_ts_gateway", "gateway", "secret")]
#[case::outgoing_rust_auth("outgoing_named_rust_auth", "auth", "secret")]
#[case::outgoing_rust_gateway("outgoing_named_rust_gateway", "gateway", "secret")]
#[case::outgoing_go_auth("outgoing_named_go_auth", "auth", "secret")]
#[case::outgoing_go_gateway("outgoing_named_go_gateway", "gateway", "secret")]
#[case::outgoing_python_auth("outgoing_named_python_auth", "auth", "secret")]
#[case::outgoing_python_gateway("outgoing_named_python_gateway", "gateway", "secret")]
// An import used only in a private helper belongs to the helper's caller, not the file's owner.
#[case::helper_closure_ts("outgoing_helper_ts", "auth", "secret")]
#[case::helper_closure_rust("outgoing_helper_rust", "auth", "secret")]
// An import inside a Rust `mod` or a Python function belongs to that symbol.
#[case::nested_scope_rust("outgoing_scoped_rust", "auth", "secret")]
#[case::nested_scope_python("outgoing_scoped_python", "auth", "secret")]
// Calls inside quote-bounded expressions and template literals count as uses.
#[case::quote_bounded_ts("outgoing_quote_bounded_ts", "auth", "secret")]
#[case::template_ts("outgoing_template_ts", "auth", "secret")]
fn precise_imports_have_one_owner(
    #[case] fixture: &str,
    #[case] importer: &str,
    #[case] target: &str,
) {
    let repo = fixture_non_git_repo(&format!("mixed_file_imports/{fixture}"));
    let hits = check_forbidden(&repo);
    let [(entity, _, message)] = hits.as_slice() else {
        panic!("{hits:?}");
    };
    assert_eq!(*entity, format!("component.{importer}"));
    assert!(
        message.contains(&format!("(component.{target})")),
        "{message}"
    );
    assert!(!message.contains(CONSERVATIVE), "{message}");
}

/// Each fixture reports its import once for each `(importer, target)` pair of owners.
#[rstest]
// A wildcard or package import reaches every owner of the destination file.
#[case::incoming_wildcard_rust("incoming_wildcard_rust", [("caller", "auth"), ("caller", "gateway")], false)]
#[case::incoming_package_go("incoming_go_package", [("caller", "auth"), ("caller", "gateway")], false)]
// An import with no named use falls back to every owner of the importing file.
#[case::side_effect_ts("outgoing_fallback_ts", [("auth", "secret"), ("gateway", "secret")], true)]
#[case::wildcard_rust("outgoing_fallback_rust", [("auth", "secret"), ("gateway", "secret")], true)]
// Tied globs without symbol claims are not a mixed file.
#[case::tied_globs("tied_globs", [("a", "secret"), ("b", "secret")], false)]
fn ambiguous_imports_reach_every_owner(
    #[case] fixture: &str,
    #[case] owners: [(&str, &str); 2],
    #[case] conservative: bool,
) {
    let repo = fixture_non_git_repo(&format!("mixed_file_imports/{fixture}"));
    let hits = check_forbidden(&repo);
    assert_eq!(hits.len(), owners.len(), "{hits:?}");
    for (importer, target) in owners {
        assert!(
            hits.iter().any(
                |(entity, _, message)| *entity == format!("component.{importer}")
                    && message.contains(&format!("(component.{target})"))
            ),
            "{importer} -> {target}: {hits:?}"
        );
    }
    for (_, _, message) in &hits {
        assert_eq!(message.contains(CONSERVATIVE), conservative, "{message}");
    }
}

#[test]
fn top_level_require_still_reaches_the_consumer_in_a_mixed_file() {
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_ts_auth");
    repo.write(
        "src/server/middleware.ts",
        "const secret = require('../secret');\nexport function verify_jwt() { return secret.leak(); }",
    );
    let hits = check_forbidden(&repo);
    assert!(hits.iter().any(|hit| hit.0 == "component.auth"), "{hits:?}");
}

#[test]
fn same_line_inline_uses_keep_distinct_rust_callers() {
    let repo = fixture_non_git_repo("mixed_file_imports/outgoing_named_rust_auth");
    repo.write(
        "src/server/middleware.rs",
        "pub fn route() { crate::secret::leak(); } pub fn verify_jwt() { crate::secret::leak(); }",
    );
    let hits = check_forbidden(&repo);
    assert_eq!(
        hits.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(),
        ["component.auth", "component.gateway"]
    );
}

#[test]
fn blood_inline_paths_keep_the_exact_declaration_and_both_symbol_owners() {
    let repo = TestRepo::from_fixture(
        r#"
        //- .ael/system.k
        ael.Component("studio") { **_doc, binds = [impl.Bind {code = [impl.Glob("*.blood")]}] }
        ael.Component("curves") { **_doc, binds = [impl.Bind {code = [impl.Symbol("scene.Ease")]}] }
        ael.Component("scores") { **_doc, binds = [impl.Bind {code = [impl.Symbol("scene.Score")]}] }
        ael.Component("shadow") {
            **_doc
            binds = [impl.Bind {code = [impl.Symbol("shadow.draw"), impl.Symbol("shadow.fade")]}]
        }
        ael.Component("timing") {
            **_doc
            forbids = [ref.Component("curves"), ref.Component("shadow"), ref.Component("scores")]
            binds = [impl.Bind {
                code = [impl.Symbol("scene.transition"), impl.Symbol("scene.Live"), impl.Symbol("scene.Score_for_Item.score")]
            }]
        }
        //- model.blood
        namespace scene; enum Ease { Out }
        fn Ease.first() {}
        fn Ease.other() {}
        trait Score { fn score() -> i32 }
        namespace light; fn draw() {}
        namespace shadow; fn draw() {} fn fade() {}
        test "smoke" { assert true }
        namespace outer.shadow; test "smoke" { assert true }
        //- timing.blood
        namespace scene
        fn transition() { light.draw(); Ease.Out }
        fn render() { transition(); Ease.first() }
        service Reader { fn get() }
        layer Live: Reader { fn get() { shadow.fade() } }
        struct Item {}
        impl Score for Item { fn score() -> i32 { 1 } }
        test "checks" { transition(); transition(); light.draw() }
        //- mock_tests.blood
        namespace scene
        priv service Mock { fn go() }
        test "mock" { Mock.go() }
    "#,
    );
    configure(&repo, "experimental=['lang:blood']");

    let hits = check_forbidden(&repo);
    assert_eq!(
        hits.iter().map(|h| h.1).collect::<Vec<_>>(),
        [2, 5, 7],
        "{hits:?}"
    );
    for ((entity, _, message), target) in hits.into_iter().zip(["curves", "shadow", "scores"]) {
        assert_eq!(entity, "component.timing");
        assert!(
            message.contains(&format!("(component.{target})")),
            "{message}"
        );
        assert!(!message.contains(CONSERVATIVE), "{message}");
    }

    let mut engine = open_engine(&repo);
    let batch = engine
        .edit_contracts_with_symbols(
            &[
                "timing.blood#scene.transition".into(),
                "model.blood#shadow.draw".into(),
            ],
            &[],
        )
        .unwrap();
    let [
        EditContractItem::Ok { contract, .. },
        EditContractItem::Ok {
            contract: shadow, ..
        },
    ] = batch.items.as_slice()
    else {
        panic!("{:?}", batch.items);
    };
    let target = contract.target_symbol.as_ref().unwrap();
    assert_eq!(target.observed_importers.production_count, 1);
    assert_eq!(target.observed_importers.test_count, 2);
    assert_eq!(
        shadow
            .target_symbol
            .as_ref()
            .unwrap()
            .observed_importers
            .test_count,
        0
    );
    assert_eq!(shadow.symbol_owners[0].symbol, "shadow::draw");
    let exact = engine
        .scan_anchors_report(&AnchorScanOptions {
            targets: vec!["model.blood#shadow.smoke".into(), "scene.Mock".into()],
            internal: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(exact.targets[0].status, AnchorTargetStatus::Resolved);
    assert_eq!(exact.targets[1].status, AnchorTargetStatus::Resolved);
    let anchors = engine
        .scan_anchors_report(&AnchorScanOptions {
            path: Some("model.blood".into()),
            match_name: Some("draw".into()),
            ..Default::default()
        })
        .unwrap();
    let recipes: std::collections::BTreeSet<_> = anchors
        .declarations
        .items
        .iter()
        .filter_map(|a| a.recipe.as_ref())
        .collect();
    assert_eq!(recipes.len(), 2);
    let local = engine
        .scan_refs_report(&RefsScanOptions {
            target: "timing.blood#scene.transition".into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    assert_eq!(local.incoming_production.total, 1);
    assert_eq!(
        local.incoming_production.items[0].owners,
        ["component.studio"]
    );
    assert_eq!(local.incoming_tests.total, 2);
    let uses = &local.incoming_tests.items;
    assert!(uses.iter().all(|site| site.owners == ["component.studio"]));
    assert_eq!(uses[0].line, uses[1].line);
    assert!(uses[0].column < uses[1].column);
    let mock = engine
        .scan_refs_report(&RefsScanOptions {
            target: "scene::Mock".into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    assert_eq!(mock.incoming_tests.total, 1);
    assert!(mock.incoming_tests.items[0].owners.is_empty());
    assert_eq!(mock.incoming_production.total, 0);
    let file = engine
        .scan_refs_report(&RefsScanOptions {
            target: "timing.blood".into(),
            direction: RefsDirection::Both,
        })
        .unwrap();
    assert_eq!(file.incoming_tests.total, 0);
    assert!(file.outgoing.items.iter().all(|s| s.file == "model.blood"));
    for (name, count) in [
        ("scene.Ease.first", 1),
        ("scene.Ease.other", 0),
        ("light.draw", 1),
        ("shadow.draw", 0),
    ] {
        let refs = engine
            .scan_refs_report(&RefsScanOptions {
                target: format!("model.blood#{name}"),
                direction: RefsDirection::In,
            })
            .unwrap();
        assert_eq!(refs.incoming_production.total, count, "{name}");
        if name == "light.draw" {
            assert_eq!(
                refs.incoming_production.items[0].owners,
                ["component.timing"]
            );
        }
    }
    let scan = engine
        .scan_report(&ScanOptions {
            symbols: true,
            tests: true,
            ..Default::default()
        })
        .unwrap();
    let tests = scan.tests.unwrap().items;
    assert_eq!(tests[0].test_file, "timing.blood");
    assert_eq!(tests[0].imports_prod, ["model.blood"]);
    let symbols = scan.symbols.unwrap();
    let counts: Vec<_> = symbols
        .items
        .iter()
        .filter(|s| s.symbol.ends_with("::draw"))
        .map(|s| (s.symbol.as_str(), s.importer_count))
        .collect();
    assert_eq!(counts, [("light::draw", 1), ("shadow::draw", 0)]);
}

#[test]
fn blood_empty_impl_headers_belong_to_the_file_not_a_shadowing_sibling() {
    let repo = TestRepo::from_fixture(
        r#"
        //- .ael/system.k
        _blocked = [ref.Extern("constraints"), ref.Component("marker")]
        ael.Component("model") {
            **_doc, forbids = _blocked, binds = [impl.Bind {code = [impl.File("mixed.blood")]}]
        }
        ael.Component("helpers") {
            **_doc, forbids = _blocked, binds = [impl.Bind {code = [impl.Symbol("echo")]}]
        }
        ael.Extern("constraints") { **_doc, binds = [impl.Bind {code = [impl.Package("std.Eq")]}] }
        ael.Component("marker") { **_doc, binds = [impl.Bind {code = [impl.File("marker.blood")]}] }
        //- marker.blood
        pub trait Marker {}
        //- mixed.blood
        pub struct Widget { n: u64 }
        impl Marker for Widget {}
        @derive impl std.Eq for Widget;
        pub fn echo(Eq: u64, Marker: u64) -> u64 { Eq + Marker }
    "#,
    );
    configure(&repo, "experimental=['lang:blood']");
    let hits = check_forbidden(&repo);
    assert_eq!(
        hits.iter()
            .map(|(owner, line, _)| (owner.as_str(), *line))
            .collect::<Vec<_>>(),
        [("component.model", 2), ("component.model", 3)]
    );
}

#[test]
fn blood_inline_tests_do_not_collide_with_production_anchor_recipes() {
    let repo = TestRepo::from_fixture(
        r#"
        //- app.blood
        test "run" { assert true }
        namespace a
        pub fn run() {}
    "#,
    );
    configure(&repo, "experimental=['lang:blood']");
    let report = open_engine(&repo)
        .scan_anchors_report(&AnchorScanOptions {
            path: Some("app.blood".into()),
            ..Default::default()
        })
        .unwrap();
    let row = report
        .declarations
        .items
        .iter()
        .find(|s| !s.is_test_entry)
        .unwrap();
    assert_eq!(row.resolution_status, AnchorResolutionStatus::Unique);
    assert_eq!(row.recipe.as_deref(), Some(r#"impl.Symbol("run")"#));
}

#[test]
fn adding_a_rust_verifier_does_not_move_a_blood_pin() {
    let repo = TestRepo::from_fixture(
        r#"
        //- app.blood
        namespace app; fn run() {} test "smoke" { run() }
        //- .ael/system.k
        ael.Component("app") { **_doc, binds = [impl.Bind {code = [impl.File("app.blood")]}] }
        ael.Operation("run") {
            **_doc, owner = ref.Component("app")
            binds = [impl.Bind {code = [impl.Symbol("run")], verifiers = [impl.Symbol("app.smoke")]}]
        }
    "#,
    );
    configure(&repo, "experimental=['lang:blood']");
    open_engine(&repo).pin().unwrap();
    let spec = std::fs::read_to_string(repo.path(".ael/system.k")).unwrap();
    repo.write("tests/other.rs", "#[test] fn smoke() {}").spec(
        "system.k",
        &spec.replace(
            r#"impl.Symbol("app.smoke")"#,
            r#"impl.Symbol("app.smoke"), impl.Symbol("other::smoke")"#,
        ),
    );
    let check = open_engine(&repo).check(&CheckOptions::default()).unwrap();
    let rules: Vec<_> = check.diagnostics().iter().map(|d| d.rule).collect();
    assert_eq!(rules, [Rule::PinNeedsUpdate]);
}

#[test]
fn blood_namespace_suffix_beats_a_source_alias_in_lookups() {
    let mut repo = TestRepo::new();
    repo.write_fixture(
        r#"
        //- src/web.blood
        namespace app; pub fn run() {}
        //- other.blood
        namespace outer.web.app; pub fn run() {}
        //- Key.blood
        test "raw" { assert true }
        //- slot.blood
        namespace std; pub struct SlotMap {} pub struct SlotMap.Key { word: u64 }
        pub fn SlotMap.Key.raw(k: SlotMap.Key) -> u64 { k.word }
        //- .ael/system.k
        ael.Component("web") { **_doc, binds = [impl.Bind {code = [impl.File("src/web.blood")]}] }
        ael.Operation("run") {
            **_doc, owner = ref.Component("web")
            binds = [impl.Bind {
                code = [impl.Symbol("web.app.run"), impl.Symbol("outer.web.app.run")]
                verifiers = [impl.Symbol("Key.raw"), impl.Symbol("std.SlotMap.Key.raw")]
            }]
        }
    "#,
    );
    configure(&repo, "experimental=['lang:blood']");
    let mut engine = open_engine(&repo);
    let name = "web::app::run";
    let refs = engine
        .scan_refs_report(&RefsScanOptions {
            target: name.into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    assert_eq!(refs.target.file, "other.blood");
    let anchors = engine
        .scan_anchors_report(&AnchorScanOptions {
            targets: vec![name.into()],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(anchors.targets[0].status, AnchorTargetStatus::Resolved);
    assert_eq!(
        anchors.targets[0].declarations[0].recipe.as_deref(),
        Some(r#"impl.Symbol("web::app::run")"#)
    );
    engine.pin().unwrap();
    let pins = ael_engine::SpecDir::new(repo.root())
        .read_pins()
        .unwrap()
        .unwrap();
    let entry = pins.entities.values().next().unwrap();
    assert_eq!(
        [
            entry.code_file(&ael_model::SymbolRef::new("web.app.run")),
            entry.verifier_file(&ael_model::SymbolRef::new("Key.raw"))
        ],
        [Some("src/web.blood"), Some("Key.blood")]
    );

    // Ownership can change which declaration the suffix picks without changing either pin.
    let spec = std::fs::read_to_string(repo.path(".ael/system.k")).unwrap();
    repo.spec(
        "system.k",
        &spec
            .replace(
                r#"impl.File("src/web.blood")"#,
                r#"impl.Glob("**/*.blood")"#,
            )
            .replace("outer.web.app.run", "src.web.app.run"),
    );
    repo.commit("change ownership without repinning");
    let mut stale = open_engine(&repo);
    let preview = stale.preview_pins().unwrap();
    assert!(!preview.delta.unwrap().items.is_empty());
    let report = stale.check(&CheckOptions::default()).unwrap();
    assert!(
        report
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::PinNeedsUpdate)
    );
    repo.write(
        "other.blood",
        "namespace inner.web.app; pub fn run(x: i32) {}",
    );
    let diff = open_engine(&repo).diff(&GitRev::head(), &Worktree).unwrap();
    assert!(
        diff.drift_findings
            .iter()
            .any(|d| d.rule == Rule::DriftSignatureChanged),
        "{:?}",
        diff.pinned_changes
    );
}

fn blood_with_ignored_namesake() -> TestRepo {
    let repo = TestRepo::new();
    repo.write_fixture(
        r#"
        //- src/web.blood
        namespace app; pub fn run() {}
        //- other.blood
        namespace outer.web.app; pub fn run() {}
        //- copy.blood
        namespace shadow.web.app; pub fn run() {}
    "#,
    );
    configure(&repo, "experimental=['lang:blood']\nignore=['copy.blood']");
    repo
}

#[test]
fn blood_pin_uses_base_visibility_when_an_ignored_namesake_enters_scope() {
    let mut repo = blood_with_ignored_namesake();
    repo.write_fixture(
        r#"
        //- .ael/system.k
        ael.Component("web") {
            **_doc, binds = [impl.Bind {code = [impl.File("src/web.blood"), impl.Symbol("web.app.run")]}]
        }
        ael.Component("copy") { **_doc, binds = [impl.Bind {code = [impl.File("copy.blood")]}] }
        ael.Operation("run") {
            **_doc, owner = ref.Component("web")
            binds = [impl.Bind {code = [impl.Symbol("web.app.run"), impl.Symbol("src.web.app.run")]}]
        }
    "#,
    );
    open_engine(&repo).pin().unwrap();
    repo.commit("pin with copy ignored");
    configure(&repo, "experimental=['lang:blood']");
    repo.write("copy.blood", "namespace shadow.web.app; pub fn probe() {}");
    repo.write(
        "other.blood",
        "namespace inner.web.app; pub fn run(x: i32) {}",
    );
    let diff = open_engine(&repo).diff(&GitRev::head(), &Worktree).unwrap();
    assert!(
        diff.drift_findings
            .iter()
            .any(|d| d.rule == Rule::DriftSignatureChanged),
        "{:?}",
        diff.pinned_changes
    );
}

#[test]
fn blood_shortened_binding_does_not_retain_an_unbound_namesake() {
    let mut repo = blood_with_ignored_namesake();
    repo.write_fixture(r#"
        //- .ael/system.k
        ael.Component("web") { **_doc, binds = [impl.Bind {code = [impl.Glob("**/*.blood")]}] }
        ael.Operation("run") {
            **_doc, owner = ref.Component("web")
            binds = [impl.Bind {code = [impl.Symbol("outer.web.app.run"), impl.Symbol("src.web.app.run")]}]
        }
    "#);
    open_engine(&repo).pin().unwrap();
    repo.commit("pin two qualified names");
    configure(&repo, "experimental=['lang:blood']");
    repo.write_fixture(
        r#"
        //- .ael/system.k
        ael.Component("web") { **_doc, binds = [impl.Bind {code = [impl.File("src/web.blood")]}] }
        ael.Component("root") { **_doc, binds = [impl.Bind {code = [impl.Glob("*.blood")]}] }
        ael.Operation("run") {
            **_doc, owner = ref.Component("web")
            binds = [impl.Bind {code = [impl.Symbol("web.app.run")]}]
        }
    "#,
    );
    let diff = open_engine(&repo).diff(&GitRev::head(), &Worktree).unwrap();
    assert!(diff.drift_findings.is_empty(), "{:?}", diff.drift_findings);
    assert_eq!(diff.pinned_changes.len(), 1);
    assert_eq!(
        diff.pinned_changes[0].status,
        PinnedChangeStatus::RemovedOrRepointed
    );
    assert_eq!(
        diff.pinned_changes[0].target,
        "other.blood#outer::web::app::run"
    );
}

#[test]
fn blood_root_test_keeps_its_module_name_beside_a_nested_namesake() {
    let repo = TestRepo::from_fixture(
        r#"
        //- checks.blood
        namespace app; test "smoke" { assert true }
        //- sub/checks.blood
        namespace app; test "smoke" { assert false }
    "#,
    );
    configure(&repo, "experimental=['lang:blood']");
    let report = open_engine(&repo)
        .scan_anchors_report(&AnchorScanOptions::default())
        .unwrap();
    let recipes: Vec<_> = report
        .declarations
        .items
        .iter()
        .map(|s| s.recipe.as_deref())
        .collect();
    assert_eq!(
        recipes,
        [
            Some(r#"impl.Symbol("checks::app::smoke")"#),
            Some(r#"impl.Symbol("sub::checks::app::smoke")"#),
        ]
    );
}

#[test]
fn blood_pins_keep_source_paths_separate_from_namespaces() {
    let repo = TestRepo::from_fixture(
        r#"
        //- src/net.blood
        namespace http.app; fn run() {} test "smoke" { run() }
        //- src/net/http.blood
        namespace app; test "smoke" { assert true }
        //- .ael/system.k
        ael.Component("app") { **_doc, binds = [impl.Bind {code = [impl.Glob("src/**")]}] }
        ael.Operation("run") {
            **_doc, owner = ref.Component("app")
            binds = [impl.Bind {
                code = [impl.Symbol("run")]
                verifiers = [impl.Symbol("http.app.smoke"), impl.Symbol("app.smoke")]
            }]
        }
    "#,
    );
    configure(&repo, "experimental=['lang:blood']");
    assert_eq!(open_engine(&repo).pin().unwrap().verifiers, 2);
    let pins = ael_engine::SpecDir::new(repo.root())
        .read_pins()
        .unwrap()
        .unwrap();
    let entry = pins.entities.values().next().unwrap();
    assert_eq!(
        entry.verifier_file(&ael_model::SymbolRef::new("app.smoke")),
        Some("src/net/http.blood")
    );
}

#[test]
fn blood_qualified_pins_track_unique_moves_and_independent_verifiers() {
    let mut repo = TestRepo::new();
    configure(&repo, "experimental=['lang:blood']");
    repo.write_fixture(r#"
        //- a.blood
        namespace app; fn read() {} test "read me" { read() }
        namespace outer.app; fn read(x: i32) {} test "read me" { assert true }
        //- b.blood
        namespace app; test "read-me" { read() } namespace cross.app; fn read() {}
        //- c.blood
        namespace app; fn read_me() { read() }
        //- .ael/system.k
        ael.Component("app") { **_doc, binds = [impl.Bind {code = [impl.Glob("*.blood")]}] }
        ael.Operation("read") {
            **_doc, owner = ref.Component("app")
            binds = [impl.Bind {
                code = [impl.Symbol("app.read"), impl.Symbol("outer.app.read"), impl.Symbol("cross.app.read")]
                verifiers = [
                    impl.Symbol("a.app.read_me"),
                    impl.Symbol("outer.app.read_me"),
                    impl.Symbol("b.app.read_me"),
                    impl.Symbol("c.app.read_me")
                ]
            }]
        }
    "#);
    let code = &std::fs::read_to_string(repo.path("a.blood")).unwrap();
    assert_eq!(open_engine(&repo).pin().unwrap().verifiers, 4);
    repo.commit("pin the three tests and the function");
    let diff = || open_engine(&repo).diff(&GitRev::head(), &Worktree).unwrap();
    repo.write("a.blood", &code.replace("fn read() {}", ""))
        .write("moved.blood", "namespace app; fn read(x: i64) {}");
    let moved = open_engine(&repo).check(&CheckOptions::default()).unwrap();
    assert!(moved.diagnostics().iter().any(|d| {
        d.rule == Rule::DriftSignatureChanged
            && d.loc
                .as_ref()
                .is_some_and(|loc| loc.file == std::path::Path::new("moved.blood"))
    }));
    assert!(
        !moved
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::PinNeedsUpdate)
    );
    repo.remove("moved.blood")
        .write("a.blood", &code.replace("x: i32", "x:i32"));
    assert!(diff().drift_findings.is_empty());
    repo.write("a.blood", &code.replace(r#"test "read me" { read() }"#, ""));
    assert!(
        diff()
            .drift_findings
            .iter()
            .any(|d| d.rule == Rule::DriftVerifierModified)
    );
    repo.write("a.blood", &code.replace("{ read() }", "{ assert true }"));
    let report = open_engine(&repo).check(&CheckOptions::default()).unwrap();
    let drift: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::DriftVerifierModified)
        .map(|d| &d.loc.as_ref().unwrap().file)
        .collect();
    assert_eq!(drift, [std::path::Path::new("a.blood")]);
    let impact = open_engine(&repo)
        .diff_impact(&GitRev::head(), &Worktree, &[])
        .unwrap();
    assert!(impact.symbols.iter().flat_map(|s| &s.evidence).any(|edge| {
        edge.detail
            .as_deref()
            .is_some_and(|s| s.contains("a.blood#app::read_me"))
    }));
    let spec = std::fs::read_to_string(repo.path(".ael/system.k")).unwrap();
    repo.write("a.blood", code);
    for ambiguous in ["read_me", "app.read_me"] {
        repo.spec("system.k", &spec.replace("a.app.read_me", ambiguous));
        let report = open_engine(&repo).check(&CheckOptions::default()).unwrap();
        assert!(
            report
                .diagnostics()
                .iter()
                .any(|d| d.rule == Rule::BindMissingVerifier
                    && d.message.contains("a::app::read_me")),
            "{:?}",
            report.diagnostics()
        );
    }
    for (deleted, spelling, removed) in [
        ("read()", "outer.app.read_me", "app::read_me"),
        ("assert true", "a.app.read_me", "outer::app::read_me"),
    ] {
        repo.write(
            "a.blood",
            &code.replace(&format!(r#"test "read me" {{ {deleted} }}"#), ""),
        )
        .spec(
            "system.k",
            &spec
                .replace(r#"impl.Symbol("outer.app.read_me"),"#, "")
                .replace("a.app.read_me", spelling),
        );
        assert_eq!(open_engine(&repo).pin().unwrap().verifiers, 3);
        let shortened = diff();
        assert!(
            shortened.drift_findings.is_empty(),
            "{:?}",
            shortened.drift_findings
        );
        assert_eq!(shortened.pinned_changes.len(), 1);
        assert_eq!(
            shortened.pinned_changes[0].status,
            PinnedChangeStatus::RemovedOrRepointed
        );
        assert_eq!(
            shortened.pinned_changes[0].target,
            format!("a.blood#{removed}")
        );
    }

    repo.write("a.blood", code);
    repo.spec(
        "system.k",
        &spec
            .replace(r#", impl.Symbol("outer.app.read")"#, "")
            .replace(r#", impl.Symbol("cross.app.read")"#, "")
            .replace(r#"impl.Symbol("b.app.read_me"),"#, "")
            .replace(r#"impl.Symbol("outer.app.read_me"),"#, ""),
    );
    let mut engine = open_engine(&repo);
    assert_eq!(engine.pin().unwrap().verifiers, 2);
    let diff = diff();
    assert!(diff.drift_findings.is_empty(), "{:?}", diff.drift_findings);
    let mut removed: Vec<_> = diff
        .pinned_changes
        .iter()
        .filter(|p| p.status == PinnedChangeStatus::RemovedOrRepointed)
        .map(|p| p.file.as_deref().unwrap())
        .collect();
    removed.sort();
    assert_eq!(removed, ["a.blood", "a.blood", "b.blood", "b.blood"]);
}

#[rstest]
#[case::private("priv")]
#[case::public("pub")]
fn blood_operations_repin_independently_across_packages(#[case] visibility: &str) {
    let mut repo = TestRepo::new();
    configure(&repo, "experimental=['lang:blood']");
    let host = &format!("namespace app; {visibility} service Host {{ fn read(x: i32); }}");
    repo.write_fixture(r#"
        //- a/package.blood
        Package { name: "a" }
        //- b/package.blood
        Package { name: "b" }
        //- .ael/system.k
        ael.Component("app") { **_doc, binds = [impl.Bind {code = [impl.Glob("*/main.blood")]}] }
        ael.Operation("read") {
            **_doc, owner = ref.Component("app")
            binds = [impl.Bind {code = [impl.Symbol("a.main.app.Host.read"), impl.Symbol("b.main.app.Host.read")]}]
        }
    "#).write("a/main.blood", host).write("b/main.blood", host);
    assert_eq!(open_engine(&repo).pin().unwrap().signatures, 2);
    repo.commit("pin both services");
    let diff = || open_engine(&repo).diff(&GitRev::head(), &Worktree).unwrap();
    repo.write(
        "a/main.blood",
        &host.replace("namespace app", "namespace other"),
    );
    assert!(
        diff()
            .drift_findings
            .iter()
            .any(|d| d.rule == Rule::DriftSignatureChanged)
    );
    repo.write("a/main.blood", &host.replace("i32", "u32"))
        .write("b/main.blood", &host.replace("i32", "u64"));
    assert_eq!(open_engine(&repo).pin().unwrap().signatures, 2);
    repo.write("b/main.blood", &host.replace("x: i32", "x:u64"));
    let repinned = || {
        let result = diff();
        assert!(
            result.drift_findings.is_empty(),
            "{:?}",
            result.drift_findings
        );
        let mut files: Vec<_> = result
            .pinned_changes
            .into_iter()
            .filter(|p| p.status == PinnedChangeStatus::Repinned)
            .map(|p| p.file.unwrap())
            .collect();
        files.sort();
        files
    };
    assert_eq!(repinned(), ["a/main.blood", "b/main.blood"]);
    repo.write("a/main.blood", &host.replace("i32", "u64"));
    assert_eq!(open_engine(&repo).pin().unwrap().signatures, 2);
    assert_eq!(repinned(), ["a/main.blood", "b/main.blood"]);
}

#[test]
fn blood_split_method_uses_only_the_explicit_caller_and_provider_owners() {
    let mut repo = TestRepo::new();
    configure(&repo, "experimental=['lang:blood']");
    repo.write_fixture(r#"
        //- .ael/system.k
        ael.Component("studio") {
            **_doc, uses = [ref.Component("ring")]
            binds = [impl.Bind {code = [impl.Glob("*.blood"), impl.Symbol("app.Ring.other")]}]
        }
        ael.Component("ring") { **_doc, binds = [impl.Bind {code = [impl.Symbol("app.Ring")]}] }
        ael.Component("factory") { **_doc, binds = [impl.Bind {code = [impl.Symbol("app.Ring.new")]}] }
        ael.Component("eval") {
            **_doc
            uses = [ref.Component("ring"), ref.Component("factory")]
            forbids = [ref.Component("studio")]
            binds = [impl.Bind {code = [impl.Symbol("app.run")]}]
        }
        //- type.blood
        namespace app; struct Ring {}
        //- ctor.blood
        namespace app; fn Ring.new() {} fn Ring.other() {}
        //- main.blood
        namespace app; fn run() {}
    "#);
    repo.commit("before call");
    repo.write("main.blood", "namespace app; fn run() { Ring.new() }");
    let mut engine = open_engine(&repo);
    let refs = engine
        .scan_refs_report(&RefsScanOptions {
            target: "main.blood#app.run".into(),
            direction: RefsDirection::Out,
        })
        .unwrap();
    assert_eq!(refs.outgoing.total, 2);
    assert_eq!(refs.outgoing.items[0].owners, ["component.factory"]);
    assert_eq!(refs.outgoing.items[1].owners, ["component.ring"]);
    let markdown = ael_engine::render_refs_markdown(&refs);
    for provider in ["ctor.blood", "type.blood"] {
        assert!(
            markdown
                .lines()
                .any(|line| line.contains("main.blood:1:27") && line.contains(provider))
        );
    }
    let base = GitRev::head();
    let target = Worktree;
    let diff = engine.diff(&base, &target).unwrap();
    assert!(diff.drift_findings.is_empty(), "{:?}", diff.drift_findings);
    let impact = engine.diff_impact(&base, &target, &[]).unwrap();
    let edges: Vec<_> = impact
        .added_import_edges
        .iter()
        .map(|e| (e.from.as_str(), e.to.as_str()))
        .collect();
    assert_eq!(
        edges,
        [
            ("component.eval", "component.factory"),
            ("component.eval", "component.ring")
        ]
    );

    // The file's component set is unchanged, but the constructor has a different owner.
    repo.commit("allowed constructor");
    let spec = std::fs::read_to_string(repo.path(".ael/system.k")).unwrap();
    repo.spec(
        "system.k",
        &spec
            .replace("Ring.new", "Ring.tmp")
            .replace("Ring.other", "Ring.new")
            .replace("Ring.tmp", "Ring.other"),
    );
    let impact = open_engine(&repo).diff_impact(&base, &target, &[]).unwrap();
    assert_eq!(impact.added_import_edges.len(), 1);
    assert_eq!(impact.added_import_edges[0].to, "component.studio");
    assert_eq!(
        impact.added_import_edges[0].declared_status,
        ImportEdgeDeclaredStatus::Forbidden
    );
}

#[test]
fn blood_package_reassignment_rechecks_unchanged_callers() {
    let mut repo = TestRepo::new();
    configure(&repo, "experimental=['lang:blood']");
    repo.write_fixture(
        r#"
        //- .ael/system.k
        ael.Component("scalar") {
            **_doc, uses = [ref.Extern("helpers")], forbids = [ref.Extern("frontend")]
            binds = [impl.Bind {code = [impl.Glob("*.blood")]}]
        }
        //- .ael/external.k
        ael.Extern("helpers") { **_doc, binds = [impl.Bind {code = [impl.Package("ui")]}] }
        ael.Extern("frontend") { **_doc }
        //- package.blood
        Package { name: "studio" deps: [Dep { name: "ui" }] }
        //- other.blood
        fn other(x: f32) -> f32 { ui.clamp01(x) }
        //- scalar.blood
        fn normalize(x: f32) -> f32 { ui.clamp01(x) }
    "#,
    );
    repo.commit("allowed external package");
    repo.write_fixture(
        r#"
        //- .ael/external.k
        ael.Extern("helpers") { **_doc }
        ael.Extern("frontend") { **_doc, binds = [impl.Bind {code = [impl.Package("ui")]}] }
    "#,
    );
    let base = GitRev::head();
    let target = Worktree;
    let mut engine = open_engine(&repo);
    let diff = engine.diff(&base, &target).unwrap();
    assert!(
        diff.drift_findings
            .iter()
            .any(|d| d.rule == Rule::ArchForbiddenDep),
        "{diff:?}"
    );
    let impact = engine.diff_impact(&base, &target, &[]).unwrap();
    assert_eq!(impact.removed_import_edges[0].to, "component.helpers");
    assert_eq!(impact.added_import_edges[0].to, "component.frontend");
    assert!(impact.has_forbidden_edge_additions);
    assert_eq!(impact.added_import_edges[0].samples.len(), 2);
    let scoped = engine
        .diff_impact(&base, &target, &["scalar.blood".into()])
        .unwrap();
    assert_eq!(scoped.added_import_edges[0].samples, ["scalar.blood:1"]);
}

#[test]
fn blood_workspace_module_can_become_a_manifest_and_back() {
    let mut repo = TestRepo::new();
    configure(&repo, "experimental=['lang:blood']");
    let file = "tools/workspace.blood";
    let code = "pub fn helper() {}\ntest \"workspace helper\" { helper() }";
    repo.write_fixture(r#"
        //- .ael/system.k
        ael.Component("tools") { **_doc, binds = [impl.Bind {code = [impl.Glob("tools/**/*.blood")]}] }
        //- tools/app/package.blood
        Package { name: "app" }
        //- tools/app/main.blood
        pub fn main() {}
    "#).write(file, code);
    let impact = |repo: &TestRepo| {
        open_engine(repo)
            .diff_impact(&GitRev::head(), &Worktree, &[file.into()])
            .unwrap()
    };
    repo.commit("ordinary source");
    repo.write(file, r#"Workspace { members: ["app"] }"#);
    let removed = impact(&repo);
    assert_eq!(removed.files[0].class, ImpactFileClass::NonSource);
    assert!(removed.files[0].owners.is_empty());
    assert_eq!(removed.files[0].previous_owners, ["component.tools"]);
    assert_eq!(removed.symbols.len(), 2);
    assert!(
        removed
            .symbols
            .iter()
            .all(|s| s.change == ImpactSymbolChangeKind::Deleted)
    );
    repo.commit("workspace manifest");
    repo.write(file, code);
    let added = impact(&repo);
    assert!(added.files[0].previous_owners.is_empty());
    assert_eq!(added.files[0].owners, ["component.tools"]);
    assert_eq!(added.symbols.len(), 2);
    assert!(
        added
            .symbols
            .iter()
            .all(|s| s.change == ImpactSymbolChangeKind::Added)
    );
}

#[test]
fn blood_manifest_edits_refresh_ownership_and_report_lost_edges_without_claiming_the_manifest() {
    let mut repo = TestRepo::new();
    configure(&repo, "experimental=['lang:blood']");
    let active = r#"Package { name: "app" }"#;
    let inactive = r#"Package { name: "app" unloaded: ["caller.blood"] }"#;
    repo.write_fixture(
        r#"
        //- .ael/system.k
        ael.Component("app") {
            **_doc, forbids = [ref.Component("data")]
            binds = [impl.Bind {code = [impl.Glob("*.blood")]}]
        }
        ael.Operation("read") {
            **_doc, owner = ref.Component("app")
            binds = [impl.Bind {code = [impl.Symbol("app.read")]}]
        }
        ael.Component("data") { **_doc, binds = [impl.Bind {code = [impl.Symbol("app.get")]}] }
        //- app.blood
        namespace app; fn main() {}
        //- caller.blood
        namespace app; fn read() { get() }
        //- data.blood
        namespace app; priv fn get() {}
    "#,
    )
    .write("package.blood", active);
    repo.commit("loaded");
    repo.write("package.blood", inactive);
    let mut engine = open_engine(&repo);
    let [manifest] = contracts(&mut engine, ["package.blood"]);
    assert_eq!(manifest.ownership, ael_model::OwnershipOutcome::NonSource);
    let impact = engine.diff_impact(&GitRev::head(), &Worktree, &[]).unwrap();
    assert_eq!(impact.files[0].class, ImpactFileClass::NonSource);
    assert_eq!(impact.removed_import_edges.len(), 1);
    assert_eq!(impact.removed_import_edges[0].to, "component.data");
    repo.write("package.blood", active);
    assert_eq!(engine.pin().unwrap().signatures, 1);

    let suite = r#"Package { name: "app" batches: [
        Batch { name: "suite" marks: [. Test] include: ["caller.blood"] }
        Batch { name: "prod" include: ["*.blood"] }
    ] }"#;
    repo.write("package.blood", suite)
        .write("caller.blood", "namespace app; fn read() {}");
    repo.commit("test batch");
    repo.write("package.blood", active)
        .write("caller.blood", "namespace app; fn read() { get() }");
    let impact = open_engine(&repo)
        .diff_impact(&GitRev::head(), &Worktree, &[])
        .unwrap();
    assert_eq!(impact.added_import_edges.len(), 1);
    assert_eq!(
        impact.added_import_edges[0].declared_status,
        ImportEdgeDeclaredStatus::Forbidden
    );
}

#[test]
fn blood_local_calls_are_not_file_edges_and_bindings_are_not_bodies() {
    let mut repo = TestRepo::new();
    configure(&repo, "experimental=['lang:blood']");
    let code = r#"extern service Host { fn finish() = "av_finish" }
service EvalPlace { fn layout(vw: f32) -> bool }
fn helper() {}
fn run() {}"#;
    repo.write("main.blood", code);
    repo.commit("baseline");
    repo.write(
        "main.blood",
        &code
            .replace("av_finish", "av_abort")
            .replace("vw: f32", "vw:f32")
            .replace("run() {}", "run() { helper() }"),
    );
    let report = open_engine(&repo)
        .diff_impact(&GitRev::head(), &Worktree, &[])
        .unwrap();
    assert!(report.added_import_edges.is_empty());
    assert!(
        !report
            .symbols
            .iter()
            .any(|s| s.symbol.starts_with("EvalPlace"))
    );
    let finish = report
        .symbols
        .iter()
        .find(|s| s.symbol == "Host::finish")
        .unwrap();
    assert!(finish.signature_changed && !finish.body_changed);
}
