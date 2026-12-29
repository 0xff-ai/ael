use super::index_config::{commit, configure, contracts};
use crate::{accepted_opts, assert_diag, assert_no_rule, open_engine, snapshot_diffs};
use DiffTarget::{Revision, Worktree};
use EngineError::InvalidInput;
use PINS_REL_PATH as PINS;
use PinnedChangeStatus::*;
use ael_engine::*;
use ael_model::{Rule::*, Severity::Error, views::PinState::*};
use ael_testkit::{TestRepo, kcl};
use itertools::Itertools;
use rstest::rstest;
use serde_json::{Value, json};

const API: &str = "src/api.rs";
const SERVICE: &str = "pub trait Service {\n type Item: Send;\n const SIZE: usize = 1;\n fn handle(&self, x: u8) -> u32;\n fn count() -> u32 { 1 }\n}\n";
const SYMBOL: &str = "impl.Symbol('Service')";
const MEMBER: &str = "impl.Symbol('Service'),impl.Symbol('Service::handle')";
const SPLIT: &str = "ael.Operation('call') {\n    owner = ref.Component('api')\n    title='Call'\n    statement='Handle a request.'\n    binds = [impl.Bind {code=[impl.Symbol('Service::handle')]}]\n}";
fn bind(r: &TestRepo, code: &str, extra: &str) {
    let anchor = if code.trim().is_empty() {
        String::new()
    } else {
        format!(
            r#"ael.Operation("bind_target") {{
    owner = ref.Component("api")
    title="Bind Target"
    statement="Anchored code."
    binds = [impl.Bind {{code = [{code}]}}]
}}
"#
        )
    };
    let spec = format!(
        r#"ael.Component("api") {{ title="API", statement="Service API.", binds = [impl.Bind {{code = [impl.Glob("src/**")]}}] }}
{anchor}
{extra}"#
    );
    r.spec("system.k", &kcl(&spec));
}
fn fixture() -> (TestRepo, Engine) {
    let mut r = TestRepo::new();
    r.with_kcl_mod("pins", &[]).write(API, SERVICE);
    bind(&r, SYMBOL, "");
    let mut e = open_engine(&r);
    e.pin().unwrap();
    r.commit("pinned");
    (r, e)
}
fn pins(r: &TestRepo) -> String {
    std::fs::read_to_string(r.path(PINS)).unwrap()
}
#[test]
fn pin_keeps_no_signature_text_for_languages_that_cannot_explain_it() {
    let (r, _) = fixture();
    assert!(pins(&r).contains("signature_hash"));
    assert!(!pins(&r).contains("signature_text"));
}
fn legacy(r: &mut TestRepo, digest: bool) -> GitRev {
    let mut data: Value = serde_json::from_str(&pins(r)).unwrap();
    data.as_object_mut().unwrap().remove("scheme");
    let map = data["entities"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .find_map(|entry| {
            entry
                .get_mut("signatures")
                .and_then(Value::as_object_mut)
                .filter(|map| !map.is_empty())
        })
        .unwrap();
    let sig = map.values_mut().next().unwrap();
    let hash = digest.then(|| blake3::hash(b"pub trait Service").to_string());
    sig["signature_hash"] = json!(hash);
    sig.as_object_mut().unwrap().remove("header_hash");
    r.write(PINS, &data.to_string());
    commit(r)
}
fn changed(e: &mut Engine, expected: &[u64]) {
    let c = e.check(&accepted_opts()).unwrap();
    let ds = c.diagnostics();
    let mut errors = ds.iter().filter(|d| d.severity == Error);
    assert!(errors.all(|d| d.rule == DriftSignatureChanged));
    let hits = ds.iter().filter(|d| d.rule == DriftSignatureChanged);
    let lines = hits.map(|d| d.loc.as_ref().unwrap().line);
    assert_eq!(lines.sorted().collect_vec(), expected);
}
#[test]
fn trait_contract() {
    let (r, mut e) = fixture();
    let args = [
        ("u8", "u16"),
        ("u32;", "u64;"),
        ("Send", "Sync"),
        ("= 1", "= 2"),
    ];
    let defaults = [("u32 {", "u64 {"), ("{ 1 }", ";"), ("u32;", "u32 { 1 }")];
    for (from, to) in args.into_iter().chain(defaults) {
        r.write(API, &SERVICE.replace(from, to));
        changed(&mut e, &[1]);
    }
}
const TS: &str =
    "export interface Service { get(id: number): string }\nexport type Code = \"a  b\" | \"c\";";
#[rstest]
#[case::trait_format(API,SYMBOL,"",SERVICE.into(),&[("{ 1 }","{ 2 }"),("x: u8)","\n x: u8, // comment\n )")],&[])]
#[case::typescript_contracts("src/api.ts","impl.Symbol('Service'),impl.Symbol('Code')","",TS.into(),&[("number","string"),("a  b","a b")],&[1,2])]
#[case::typescript_format("src/api.ts","impl.Symbol('Service'),impl.Symbol('Code')","",TS.into(),&[("number)","number, /* id */)"),(" | ","\n | ")],&[])]
#[case::nested(API,MEMBER,"",SERVICE.into(),&[("u32;","u64;")],&[4])]
#[case::header(API,MEMBER,"",SERVICE.into(),&[("u32;","u64;"),("Service","Service: Sync")],&[1,4])]
#[case::split(API,SYMBOL,SPLIT,SERVICE.into(),&[("= 1","= 2"),("u8","u16")],&[1,4])]
#[case::adjacent(API,"impl.Symbol('Service'),impl.Symbol('sibling')","",format!("{} pub fn sibling(x: u8) {{}}",SERVICE.trim_end()),
    &[("= 1","= 2"),("sibling(x: u8","sibling(x: u16")],&[1,6])]
fn member_span(
    #[case] file: &str,
    #[case] code: &str,
    #[case] extra: &str,
    #[case] src: String,
    #[case] edits: &[(&str, &str)],
    #[case] lines: &[u64],
) {
    let (mut r, mut e) = fixture();
    r.remove(API);
    bind(&r, code, extra);
    r.write(file, &src);
    e.pin().unwrap();
    r.commit("contract");
    let edit = edits.iter().fold(src, |s, &(from, to)| s.replace(from, to));
    r.write(file, &edit);
    changed(&mut e, lines);
    if extra == SPLIT {
        r.write_fixture(
            r#"
                //- .ael/changes/handle.k
                change.Change("handle") {
                 title="Handle", statement="Migrate the method.", base="HEAD", rationale="Widen the argument."
                 waivers=[change.Waiver { rule="drift/signature-changed", scope=[ref.Operation("call")], reason="Accept the wider argument." }]
                }
            "#,
        );
        changed(&mut e, &[1]);
    }
}
#[rstest]
#[case::zero(0, "")]
#[case::future(99, "")]
#[case::future_shape(99, r#"{"scheme":99,"entities":[]}"#)]
#[case::corrupt(1, "{")]
#[cfg_attr(unix, case::symlink(2, "link"))]
fn historical_scheme(#[case] scheme: u32, #[case] payload: &str) {
    let (mut r, mut e) = fixture();
    let good = GitRev::parse("HEAD~1").unwrap();
    let prior = Revision(good.clone());
    #[cfg(unix)]
    if payload == "link" {
        r.remove(PINS);
        std::os::unix::fs::symlink("system.k", r.path(PINS)).unwrap();
        r.git(&["add", PINS]);
        r.git(&["commit", "-m", "link"]);
        assert!(e.diff(&GitRev::head(), &prior).is_err());
        return;
    }
    let mut data: Value = serde_json::from_str(&pins(&r)).unwrap();
    data["scheme"] = scheme.into();
    let encoded = data.to_string();
    let bytes = if payload.is_empty() {
        &encoded
    } else {
        payload
    };
    r.write(PINS, bytes);
    let bad = commit(&mut r);
    let historical = e.diff(&bad, &prior);
    let live = e.diff(&good, &Worktree).unwrap_err();
    let head = e.diff(&good, &Revision(bad)).unwrap_err();
    if payload == "{" {
        historical.unwrap();
        return;
    }
    let msg = format!("unsupported pinfile scheme {scheme}");
    let c = e.check(&accepted_opts()).unwrap();
    assert_diag(c.diagnostics(), PinInvalid, None, &msg, "scheme");
    assert_no_rule(c.diagnostics(), DriftSignatureChanged, "scheme");
    let invalid = |err| assert!(matches!(err,InvalidInput(s) if s.contains(&msg)));
    invalid(historical.unwrap_err());
    invalid(live);
    invalid(head);
    invalid(e.pin().unwrap_err());
    invalid(e.migrate_pins().unwrap_err());
    invalid(e.pins_are_current().unwrap_err());
    assert_eq!(pins(&r), bytes);
}
#[rstest]
#[case::stale(vec![(API,SERVICE.replace("Service","Service: Sync"))],&["Service"])]
#[case::verifiers(vec![("tests/spec.rs","#[test] fn safe() { assert!(false); }".into()),("proof.txt","different".into()),
    ("src/guard.rs","// @ael-label guard\nfn guard() { changed(); }".into())],&["tests::spec::safe","proof.txt","guard"])]
fn migration_refusal(#[case] edits: Vec<(&str, String)>, #[case] keys: &[&str]) {
    let (mut r, mut e) = fixture();
    r.write_fixture(
        r#"
            //- .ael/proof.k
            ael.Invariant("safe") {
                category="safety"
                title="Safe"
                statement="Safe."
                scope=[ref.Component("api")]
                binds = [
                    impl.Bind {
                        verifiers=[impl.Symbol("tests::spec::safe"),impl.File("proof.txt"),impl.Label("guard")]
                    }
                ]
            }

            //- tests/spec.rs
            #[test] fn safe() { assert!(true); }

            //- proof.txt
            proof
        "#,
    );
    let guard = "// @ael-label guard\nfn guard() { work(); }";
    r.write("src/guard.rs", guard);
    e.pin().unwrap();
    let base = legacy(&mut r, true);
    let old = pins(&r);
    e.migrate_pins().unwrap();
    let head = Revision(commit(&mut r));
    for (file, src) in &edits {
        r.write(file, src);
    }
    assert!(!e.diff(&base, &head).unwrap().needs_pr_review());
    r.write(PINS, &old);
    let err = e.migrate_pins().unwrap_err();
    assert_eq!(pins(&r), old);
    let message = err.to_string();
    assert!(keys.iter().all(|k| message.contains(k)), "{message}");
    if edits[0].0 == API {
        assert!(matches!(err, InvalidInput(_)));
        r.remove(PINS);
        assert!(e.migrate_pins().is_err());
        assert!(!r.path(PINS).exists());
    } else {
        e.pin().unwrap();
        assert_eq!(e.diff(&base, &Worktree).unwrap().pinned_changes.len(), 3);
    }
}
#[test]
fn edit_scheme() {
    let (mut r, mut e) = fixture();
    let state = |e: &mut Engine| contracts(e, [API])[0].anchors[0].pin_state;
    assert_eq!(state(&mut e), Match);
    r.write(API, &SERVICE.replace("Send", "Sync"));
    assert_eq!(state(&mut e), SignatureChanged);
    legacy(&mut r, true);
    assert_eq!(state(&mut e), Match);
    legacy(&mut r, false);
    assert_eq!(state(&mut e), SignatureChanged);
    changed(&mut e, &[1]);
    bind(&r, "impl.Symbol('crate::api')", "");
    e.pin().unwrap();
    assert_eq!(state(&mut e), Match);
}
#[test]
fn scheme_migration() {
    let (mut r, mut e) = fixture();
    let base = legacy(&mut r, true);
    let scheme = |r: &TestRepo| SpecDir::new(r.root()).read_pins().unwrap().unwrap().scheme;
    assert_eq!(scheme(&r), 1);
    changed(&mut e, &[]);
    e.migrate_pins().unwrap();
    assert_eq!(scheme(&r), 2);
    for d in snapshot_diffs(&mut e, &base, commit(&mut r)) {
        assert!(d.drift_findings.is_empty() && d.pinned_changes.is_empty());
    }
    let valid = pins(&r);
    r.write(PINS, r#"{"scheme":2}"#);
    let d = e.diff(&base, &Worktree).unwrap();
    assert!(d.needs_pr_review());
    assert_diag(&d.drift_findings, PinInvalid, None, "", "digest");
    r.write(PINS, &valid);
    bind(&r, MEMBER, "");
    e.pin().unwrap();
    assert!(e.diff(&base, &Worktree).unwrap().needs_pr_review());
}
#[rstest]
#[case::repin(Repinned)]
#[case::remove(RemovedOrRepointed)]
fn migration_changes(#[case] status: PinnedChangeStatus) {
    let (mut r, mut e) = fixture();
    let base = legacy(&mut r, true);
    if status == Repinned {
        r.write(API, &SERVICE.replace("u32;", "u64;"));
        changed(&mut e, &[]);
        let ds = e.diff(&base, &Worktree).unwrap().drift_findings;
        assert_diag(&ds, DriftSignatureChanged, None, "", "legacy");
        e.migrate_pins().unwrap();
    } else {
        r.write("src/keep.rs", "pub fn keep() {}");
        configure(&r, "ignore=['src/api.rs']");
        bind(&r, "", "");
        e.pin().unwrap();
    }
    for d in snapshot_diffs(&mut e, &base, commit(&mut r)) {
        assert_no_rule(&d.drift_findings, PinInvalid, "migration");
        let p = d.pinned_changes.iter().exactly_one().unwrap();
        assert_eq!(p.status, status);
        assert!(p.target.ends_with("Service"));
    }
}
#[test]
fn scheme_partial_label() {
    let (mut r, mut e) = fixture();
    bind(&r, "impl.Label('gate'),impl.Symbol('Service')", "");
    let tag = "// @ael-label gate\n";
    let src = format!("{tag}{SERVICE}");
    r.write(API, &src);
    e.pin().unwrap();
    let base = commit(&mut r);
    let old = pins(&r);
    r.write(API, &format!("{src}{tag}"));
    let head = commit(&mut r);
    assert!(!e.pins_are_current().unwrap());
    let check = e.check(&accepted_opts()).unwrap();
    let ds = check.diagnostics();
    let mut labels = ds.iter().filter(|d| d.rule == DriftLabelModified);
    assert!(labels.any(|d| d.loc.as_ref().unwrap().line == 8));
    for d in snapshot_diffs(&mut e, &base, head) {
        assert_diag(&d.drift_findings, DriftLabelModified, None, "", "label");
        assert!(d.pinned_changes.is_empty());
    }
    for result in [e.pin(), e.migrate_pins()] {
        assert!(result.unwrap_err().to_string().contains("gate"));
        assert_eq!(pins(&r), old);
    }
    let edited = src.replace("{ 1 }", "{ 2 }");
    r.write(API, &edited);
    e.pin().unwrap();
    let d = e.diff(&base, &Worktree).unwrap();
    assert_eq!(d.pinned_changes.len(), 1);
    assert_eq!(d.pinned_changes[0].status, Repinned);
    r.write(API, &format!("{edited}{tag}"));
    let d = e.diff(&base, &Worktree).unwrap();
    assert!(d.pinned_changes.is_empty());
    let ds = d.drift_findings;
    assert_diag(&ds, DriftLabelModified, None, "gate", "partial");
}
#[test]
fn readonly_scheme_summary() {
    let (mut r, _) = fixture();
    for (scheme, key, h) in [(1, "old", "a"), (2, "new", "b")] {
        let data = json!({"scheme":scheme,"entities":{"component.api":{
        "signatures":{"Service":{"file":API,"signature_hash":h},(key):{"file":API}},
        "verifier_symbols":{"verify":{"file":API,"signature_hash":h,"body_hash":h}},
        "verifier_files":{"proof.txt":{"content_hash":h}},
        "labels":{"guard":{"scope_hashes":[h]}}
        }}});
        r.write(PINS, &data.to_string());
        if scheme == 1 {
            r.commit("legacy");
        }
    }
    let git = GitRepo::new(r.root());
    let msg = &git.check_readonly_spec(&GitRev::head()).unwrap()[0].message;
    assert!(msg.contains("pin scheme 1 → 2"));
    let keys = ["old", "new", "verify", "proof.txt", "guard"];
    assert!(keys.iter().all(|s| msg.contains(s)));
    assert!(!msg.contains("Service"));
}
