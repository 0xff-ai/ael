//! Symbol-precise incoming import attribution and mixed-owner outgoing forbidden imports.

use ael_engine::{
    AnchorScanOptions, AnchorTargetStatus, CheckOptions, EditContractItem, Engine, RefsDirection,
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
    let repo = TestRepo::non_git();
    configure(&repo, "experimental=['lang:blood']");
    repo.spec("system.k", &ael_testkit::kcl(r#"
ael.Component("studio") { title = "Studio", statement = "Render frames." }
impl.Bind(ref.component("studio")) { code = [impl.glob("*.blood")] }
ael.Operation(ref.component("studio"), "fade") { title = "Fade", statement = "Fade to black." }
impl.Bind(ref.component("studio").operation("fade")) { code = [impl.label("gradient")] }
ael.Component("curves") { title = "Curves", statement = "Define easing curves." }
impl.Bind(ref.component("curves")) { code = [impl.symbol("scene.Ease")] }
ael.Component("scores") { title = "Scores", statement = "Score individual items." }
impl.Bind(ref.component("scores")) { code = [impl.symbol("scene.Score")] }
ael.Component("shadow") { title = "Shadow", statement = "Draw shadows." }
impl.Bind(ref.component("shadow")) { code = [impl.symbol("shadow.draw"), impl.symbol("shadow.fade")] }
ael.Component("timing") { title = "Timing", statement = "Time transitions.", forbids = [ref.component("curves"), ref.component("shadow"), ref.component("scores")] }
impl.Bind(ref.component("timing")) { code = [impl.symbol("scene.transition"), impl.symbol("scene.Live"), impl.symbol("scene.Score_for_Item.score")] }
"#))
        .write("model.blood", r#"namespace scene; enum Ease { Out }
fn Ease.first() {}
fn Ease.other() {}
trait Score { fn score() -> i32 }
namespace light; fn draw() {}
namespace shadow; fn draw() {} fn fade() { // @ael-label gradient
    ()
}
test "smoke" { assert true }
namespace outer.shadow; test "smoke" { assert true }"#)
        .write("timing.blood", r#"namespace scene
fn transition() { light.draw(); Ease.Out }
fn render() { transition(); Ease.first() }
service Reader { fn get() }
layer Live: Reader { fn get() { shadow.fade() } }
struct Item {}
impl Score for Item { fn score() -> i32 { 1 } }
test "checks" { transition(); transition(); light.draw() }"#)
        .write("mock_tests.blood", r#"namespace scene
priv service Mock { fn go() }
test "mock" { Mock.go() }"#);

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
                "model.blood#shadow.fade".into(),
            ],
            &[],
        )
        .unwrap();
    let [
        EditContractItem::Ok { contract, .. },
        EditContractItem::Ok {
            contract: shadow, ..
        },
        EditContractItem::Ok { contract: fade, .. },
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
    assert!(shadow.code_bindings.iter().all(|s| s.label.is_none()));
    assert!(fade.code_bindings.iter().any(|s| s.label.is_some()));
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
    let repo = TestRepo::non_git();
    configure(&repo, "experimental=['lang:blood']");
    repo.spec("system.k", &ael_testkit::kcl(r#"
ael.Component("model") { title="Model", statement="Define widgets.", forbids=[ref.component("constraints"), ref.component("marker")] }
impl.Bind(ref.component("model")) { code=[impl.file("mixed.blood")] }
ael.Component("helpers") { title="Helpers", statement="Echo values.", forbids=[ref.component("constraints"), ref.component("marker")] }
impl.Bind(ref.component("helpers")) { code=[impl.symbol("echo")] }
ael.Component("constraints") { title="Constraints", statement="Define traits.", external=True }
impl.Bind(ref.component("constraints")) { code=[impl.package("std.Eq")] }
ael.Component("marker") { title="Marker", statement="Mark widgets." }
impl.Bind(ref.component("marker")) { code=[impl.file("marker.blood")] }
"#))
    .write("marker.blood", "pub trait Marker {}")
    .write("mixed.blood", "pub struct Widget { n: u64 }
impl Marker for Widget {}
@derive impl std.Eq for Widget;
pub fn echo(Eq: u64, Marker: u64) -> u64 { Eq + Marker }");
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
    let repo = TestRepo::non_git();
    configure(&repo, "experimental=['lang:blood']");
    repo.write(
        "app.blood",
        "test \"run\" { assert true }\nnamespace a\npub fn run() {}",
    );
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
    assert_eq!(
        row.resolution_status,
        ael_engine::AnchorResolutionStatus::Unique
    );
    assert_eq!(row.recipe.as_deref(), Some(r#"impl.symbol("run")"#));
}

#[test]
fn blood_file_scoped_pins_track_unique_moves_and_independent_verifiers() {
    let mut repo = TestRepo::new();
    configure(&repo, "experimental=['lang:blood']");
    let code = r#"
        namespace app; fn read() {} test "read me" { read() }
        namespace outer.app; fn read(x: i32) {} test "read me" { assert true }
    "#;
    repo.write("a.blood", code)
        .write(
            "b.blood",
            r#"namespace app; test "read-me" { read() } namespace cross.app; fn read() {}"#,
        )
        .write("c.blood", "namespace app; fn read_me() { read() }")
        .spec(
            "system.k",
            &ael_testkit::kcl(
                r#"
ael.Component("app") { title = "App", statement = "Read files." }
impl.Bind(ref.component("app")) { code = [impl.glob("*.blood")] }
ael.Operation(ref.component("app"), "read") { title = "Read", statement = "Read one file." }
impl.Bind(ref.component("app").operation("read")) {
    code = [impl.symbol("app.read"), impl.symbol("outer.app.read"), impl.symbol("cross.app.read")]
    verifiers = [
        impl.symbol("app.read_me", file="a.blood"),
        impl.symbol("outer.app.read_me", file="a.blood"),
        impl.symbol("app.read_me", file="b.blood"),
        impl.symbol("app.read_me", file="c.blood")
    ]
}
"#,
            ),
        );
    assert_eq!(open_engine(&repo).pin().unwrap().verifiers, 4);
    repo.commit("pin the three tests and the function");
    let diff = || {
        open_engine(&repo)
            .diff(
                &ael_engine::GitRev::head(),
                &ael_engine::DiffTarget::Worktree,
            )
            .unwrap()
    };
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
        .diff_impact(
            &ael_engine::GitRev::head(),
            &ael_engine::DiffTarget::Worktree,
            &[],
        )
        .unwrap();
    assert!(impact.symbols.iter().flat_map(|s| &s.evidence).any(|edge| {
        edge.detail
            .as_deref()
            .is_some_and(|s| s.contains("a.blood#app::read_me"))
    }));
    let spec = std::fs::read_to_string(repo.path(".ael/system.k")).unwrap();
    repo.write("a.blood", code);
    for (ambiguous, suggestion) in [
        (
            r#""read_me", file="a.blood""#,
            "across app::read_me (a.blood:",
        ),
        (
            r#""read_me""#,
            r#"impl.symbol("app::read_me", file = "a.blood")"#,
        ),
    ] {
        repo.spec(
            "system.k",
            &spec.replace(r#""app.read_me", file="a.blood""#, ambiguous),
        );
        let report = open_engine(&repo).check(&CheckOptions::default()).unwrap();
        assert!(
            report
                .diagnostics()
                .iter()
                .any(|d| d.rule == Rule::BindMissingVerifier && d.message.contains(suggestion)),
            "{:?}",
            report.diagnostics()
        );
    }
    // The survivor's shortened spelling selected its namesake or was ambiguous in the base.
    for (deleted, spelling, removed) in [
        ("read()", "app.read_me", "app::read_me"),
        ("assert true", "read_me", "outer::app::read_me"),
    ] {
        repo.write(
            "a.blood",
            &code.replace(&format!(r#"test "read me" {{ {deleted} }}"#), ""),
        )
        .spec(
            "system.k",
            &spec
                .replace(r#"impl.symbol("outer.app.read_me", file="a.blood"),"#, "")
                .replace(
                    r#""app.read_me", file="a.blood""#,
                    &format!(r#""{spelling}", file="a.blood""#),
                ),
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
            ael_engine::PinnedChangeStatus::RemovedOrRepointed
        );
        assert_eq!(
            shortened.pinned_changes[0].target,
            format!("a.blood::{removed}")
        );
    }

    repo.write("a.blood", code);
    repo.spec(
        "system.k",
        &spec
            .replace(r#", impl.symbol("outer.app.read")"#, "")
            .replace(r#", impl.symbol("cross.app.read")"#, "")
            .replace(r#"impl.symbol("app.read_me", file="b.blood"),"#, "")
            .replace(r#"impl.symbol("outer.app.read_me", file="a.blood"),"#, ""),
    );
    let mut engine = open_engine(&repo);
    assert_eq!(engine.pin().unwrap().verifiers, 2);
    let diff = diff();
    assert!(diff.drift_findings.is_empty(), "{:?}", diff.drift_findings);
    let mut removed: Vec<_> = diff
        .pinned_changes
        .iter()
        .filter(|p| p.status == ael_engine::PinnedChangeStatus::RemovedOrRepointed)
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
    repo.write("a/package.blood", r#"Package { name: "a" }"#)
        .write("b/package.blood", r#"Package { name: "b" }"#)
        .write("a/main.blood", host)
        .write("b/main.blood", host)
        .spec("system.k", &ael_testkit::kcl(r#"
ael.Component("app") { title = "App", statement = "Read from hosts." }
impl.Bind(ref.component("app")) { code = [impl.glob("*/main.blood")] }
ael.Operation(ref.component("app"), "read") { title = "Read", statement = "Read one value." }
impl.Bind(ref.component("app").operation("read")) {
    code = [impl.symbol("Host.read", file="a/main.blood"), impl.symbol("Host.read", file="b/main.blood")]
}
"#));
    assert_eq!(open_engine(&repo).pin().unwrap().signatures, 2);
    repo.commit("pin both services");
    let diff = || {
        open_engine(&repo)
            .diff(
                &ael_engine::GitRev::head(),
                &ael_engine::DiffTarget::Worktree,
            )
            .unwrap()
    };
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
    repo.write("b/main.blood", &host.replace("i32", "u64"));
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
            .filter(|p| p.status == ael_engine::PinnedChangeStatus::Repinned)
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
    repo.spec("system.k", &ael_testkit::kcl(r#"
ael.Component("studio") { title="Studio", statement="Make frames.", uses=[ref.component("ring")] }
impl.Bind(ref.component("studio")) { code=[impl.glob("*.blood"), impl.symbol("app.Ring.other")] }
ael.Component("ring") { title="Ring", statement="Store frames." }
impl.Bind(ref.component("ring")) { code=[impl.symbol("app.Ring")] }
ael.Component("factory") { title="Create", statement="Create a ring." }
impl.Bind(ref.component("factory")) { code=[impl.symbol("app.Ring.new")] }
ael.Component("eval") { title="Evaluate", statement="Evaluate frames.", uses=[ref.component("ring"), ref.component("factory")], forbids=[ref.component("studio")] }
impl.Bind(ref.component("eval")) { code=[impl.symbol("app.run")] }
"#)).write("type.blood", "namespace app; struct Ring {}")
        .write("ctor.blood", "namespace app; fn Ring.new() {} fn Ring.other() {}")
        .write("main.blood", "namespace app; fn run() {}");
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
    let base = ael_engine::GitRev::head();
    let target = ael_engine::DiffTarget::Worktree;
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
        ael_engine::ImportEdgeDeclaredStatus::Forbidden
    );
}

#[test]
fn blood_package_reassignment_rechecks_unchanged_callers() {
    let mut repo = TestRepo::new();
    configure(&repo, "experimental=['lang:blood']");
    let spec = ael_testkit::kcl(
        r#"
ael.Component("scalar") { title="Scalar", statement="Remap values.", uses=[ref.component("helpers")], forbids=[ref.component("frontend")] }
impl.Bind(ref.component("scalar")) { code=[impl.glob("*.blood")] }
ael.Component("helpers") { title="Helpers", statement="Clamp values.", external=True }
ael.Component("frontend") { title="Frontend", statement="Display values.", external=True }
impl.Bind(ref.component("helpers")) { code=[impl.package("ui")] }
"#,
    );
    repo.spec("system.k", &spec)
        .write(
            "package.blood",
            r#"Package { name: "studio" deps: [Dep { name: "ui" }] }"#,
        )
        .write("other.blood", "fn other(x: f32) -> f32 { ui.clamp01(x) }")
        .write(
            "scalar.blood",
            "fn normalize(x: f32) -> f32 { ui.clamp01(x) }",
        );
    repo.commit("allowed external package");
    repo.spec(
        "system.k",
        &spec.replace(
            "impl.Bind(ref.component(\"helpers\"))",
            "impl.Bind(ref.component(\"frontend\"))",
        ),
    );
    let base = ael_engine::GitRev::head();
    let target = ael_engine::DiffTarget::Worktree;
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
    repo.spec(
        "system.k",
        &ael_testkit::kcl(
            r#"
ael.Component("tools") { title="Tools", statement="Manage workspaces." }
impl.Bind(ref.component("tools")) { code=[impl.glob("tools/**/*.blood")] }
"#,
        ),
    )
    .write(file, code)
    .write("tools/app/package.blood", r#"Package { name: "app" }"#)
    .write("tools/app/main.blood", "pub fn main() {}");
    let impact = |repo: &TestRepo| {
        open_engine(repo)
            .diff_impact(
                &ael_engine::GitRev::head(),
                &ael_engine::DiffTarget::Worktree,
                &[file.into()],
            )
            .unwrap()
    };
    repo.commit("ordinary source");
    repo.write(file, r#"Workspace { members: ["app"] }"#);
    let removed = impact(&repo);
    assert_eq!(
        removed.files[0].class,
        ael_engine::ImpactFileClass::NonSource
    );
    assert!(removed.files[0].owners.is_empty());
    assert_eq!(removed.files[0].previous_owners, ["component.tools"]);
    assert_eq!(removed.symbols.len(), 2);
    assert!(
        removed
            .symbols
            .iter()
            .all(|s| s.change == ael_engine::ImpactSymbolChangeKind::Deleted)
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
            .all(|s| s.change == ael_engine::ImpactSymbolChangeKind::Added)
    );
}

#[test]
fn blood_manifest_edits_refresh_ownership_and_report_lost_edges_without_claiming_the_manifest() {
    let mut repo = TestRepo::new();
    configure(&repo, "experimental=['lang:blood']");
    let active = r#"Package { name: "app" }"#;
    let inactive = r#"Package { name: "app" unloaded: ["caller.blood"] }"#;
    repo.spec(
        "system.k",
        &ael_testkit::kcl(
            r#"
ael.Component("app") { title="App", statement="Read values.", forbids=[ref.component("data")] }
impl.Bind(ref.component("app")) { code=[impl.glob("*.blood")] }
ael.Operation(ref.component("app"), "read") { title="Read", statement="Read one value." }
impl.Bind(ref.component("app").operation("read")) { code=[impl.symbol("app.read")] }
ael.Component("data") { title="Data", statement="Store values." }
impl.Bind(ref.component("data")) { code=[impl.symbol("app.get")] }
"#,
        ),
    )
    .write("package.blood", active)
    .write("app.blood", "namespace app; fn main() {}")
    .write("caller.blood", "namespace app; fn read() { get() }")
    .write("data.blood", "namespace app; priv fn get() {}");
    repo.commit("loaded");
    repo.write("package.blood", inactive);
    let mut engine = open_engine(&repo);
    let [manifest] = contracts(&mut engine, ["package.blood"]);
    assert_eq!(manifest.ownership, ael_model::OwnershipOutcome::NonSource);
    let impact = engine
        .diff_impact(
            &ael_engine::GitRev::head(),
            &ael_engine::DiffTarget::Worktree,
            &[],
        )
        .unwrap();
    assert_eq!(
        impact.files[0].class,
        ael_engine::ImpactFileClass::NonSource
    );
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
        .diff_impact(
            &ael_engine::GitRev::head(),
            &ael_engine::DiffTarget::Worktree,
            &[],
        )
        .unwrap();
    assert_eq!(impact.added_import_edges.len(), 1);
    assert_eq!(
        impact.added_import_edges[0].declared_status,
        ael_engine::ImportEdgeDeclaredStatus::Forbidden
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
        .diff_impact(
            &ael_engine::GitRev::head(),
            &ael_engine::DiffTarget::Worktree,
            &[],
        )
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
