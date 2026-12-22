use crate::{assert_daemon_parity, run, run_json, run_text, rust_repo, spec_kcl};
use ael_testkit::TestRepo;
use serde_json::Value;

fn review_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("review", &[])
        .write("src/db.ts", "export const db = 1;\n")
        .write("src/util.ts", "export const util = 2;\n")
        .write("loose.ts", "export const loose = 3;\n")
        .write("tests/api.test.ts", "test('api', () => {});\n")
        .spec(
            "system.k",
            &spec_kcl(
                r#"
ael.Component("api") {
    title = "API", statement = "Serves requests."
    uses = [ref.component("util"), ref.component("quiet")]
    forbids = [ref.component("db")]
}
ael.Component("db") { title = "DB", statement = "Storage." }
ael.Component("util") { title = "Utilities", statement = "Shared code." }
ael.Component("quiet") { title = "Quiet", statement = "No imports." }
ael.Config(ref.component("api"), "unused") { title = "Unused", statement = "Unused.", set_at = "boot" }
ael.Operation(ref.component("api"), "serve") { title = "Serve", statement = "Serves clients." }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api.ts")] }
impl.Bind(ref.component("db")) { code = [impl.glob("src/db.ts")] }
impl.Bind(ref.component("util")) { code = [impl.glob("src/util.ts")] }
impl.Bind(ref.component("api").operation("serve")) {
    code = [impl.symbol("serve", "src/api.ts")]
    verifiers = [impl.file("tests/api.test.ts")]
    gaps = [impl.Gap { reason = "Timeout path untested." }]
}
ael.Invariant("missing") { title = "Missing", statement = "No tests.", scope = [ref.component("api")] }
"#,
            ),
        );
    repo.write("src/api.ts", "import { db } from './db';\nimport { util } from './util';\nexport function serve() { return db + util; }\nexport function serve_client() { return serve(); }\n");
    repo.commit("initial API");
    repo
}

#[test]
fn challenge_combines_filters_and_scopes_all_findings_to_changes() {
    let repo = review_repo();
    let root = repo.root();
    let all = run_json(root, &["challenge", "--json"], false);
    let unchanged = run_json(root, &["challenge", "--changed", "--json"], false);
    for kind in ["symbols", "boundaries", "evidence"] {
        assert!(all[kind]["total"].as_u64().unwrap() > 0);
        assert_eq!(unchanged[kind]["total"], 0);
    }
    repo.write("src/api.ts", "import { db } from './db';\nexport function serve() { return db; }\nexport function serve_fast() { return serve(); }\n");
    let evidence = run_json(
        root,
        &[
            "challenge",
            "--evidence",
            "--changed",
            "--base",
            "HEAD",
            "--json",
        ],
        false,
    );
    assert_eq!(
        obligation(&evidence, "api::serve")["verifiers"][0]["file"],
        "tests/api.test.ts"
    );
    let changed = assert_daemon_parity(
        root,
        &[
            "challenge",
            "--changed",
            "--symbols",
            "--boundaries",
            "--json",
        ],
    );
    assert_eq!(changed["symbols"]["items"][0]["qualified"], "serve_fast");
    assert!(changed.get("evidence").is_none());
    let edges = changed["boundaries"]["items"].as_array().unwrap();
    assert!(edges.iter().any(|e| e["to"] == "util"));
    assert!(edges.iter().all(|e| e["file"] != "loose.ts"));
}

#[test]
fn symbols_respect_receiver_scope_and_component_ownership() {
    let go = TestRepo::non_git();
    go.write("go.mod", "module example.org/app\n\ngo 1.22\n")
        .write(
            "internal/server/evaluation/eval.go",
            "package evaluation\ntype Server struct{}\nfunc (s *Server) Boolean() bool { return true }\nfunc (s *Server) Batch() bool { return true }\n",
        )
        .write(
            "internal/server/evaluation/ofrep.go",
            "package evaluation\nfunc (s *Server) OFREPFlagEvaluation() bool { return true }\n",
        )
        .write(
            "internal/server/auth/server.go",
            "package auth\ntype Server struct{}\nfunc (s *Server) Ping() bool { return true }\n",
        )
        .with_kcl_mod("goserver", &[])
        .spec(
            "system.k",
            &spec_kcl(
                r#"
ael.Component("server") { title = "Server", statement = "Eval server." }
ael.Operation(ref.component("server"), "Boolean") { title = "Boolean", statement = "Evaluates." }
impl.Bind(ref.component("server")) { code = [impl.glob("internal/server/**")] }
impl.Bind(ref.component("server").operation("Boolean")) {
    code = [impl.symbol("Server::Boolean", "internal/server/evaluation/eval.go")]
}
"#,
            ),
        );
    let go_rep = run_json(go.root(), &["challenge", "--symbols", "--json"], false);
    let cands = go_rep["symbols"]["items"].as_array().unwrap();
    for name in ["Server::Batch", "Server::OFREPFlagEvaluation"] {
        assert!(cands.iter().any(|row| row["qualified"] == name));
    }
    assert!(cands.iter().all(|row| row["qualified"] != "Server::Ping"));
    let mixed = TestRepo::non_git();
    mixed
        .write("package.json", "{ \"name\": \"mixed\" }\n")
        .write(
            "src/shared.ts",
            "export function connect(): boolean { return true; }\n\
export function alphaInner(): boolean { return true; }\n\
export function alpha(): boolean { return alphaInner(); }\n\
export class Stray { run(): boolean { return true; } }\n\
export class Beta {\n\
    runInner(): boolean { return true; }\n\
    run(): boolean { return this.runInner(); }\n\
}\n",
        )
        .write("include/net.h", "int net_open(void);\nint net_open_fast(void);\n")
        .write("csrc/unanchored.c", "int net_open_fast(void) { return 0; }\n")
        .with_kcl_mod("mixed", &[])
        .spec(
            "system.k",
            &spec_kcl(
                r#"
ael.Component("alpha") { title = "Alpha", statement = "Alpha." }
ael.Component("beta") { title = "Beta", statement = "Symbol owner for Beta." }
ael.Component("cnet") { title = "C Net", statement = "C net." }
ael.Operation(ref.component("alpha"), "alpha_op") { title = "Alpha", statement = "Alpha." }
ael.Operation(ref.component("beta"), "beta_op") { title = "Beta", statement = "Beta." }
ael.Operation(ref.component("cnet"), "net_open") { title = "Open", statement = "Opens." }
impl.Bind(ref.component("alpha")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("beta")) { code = [impl.symbol("Beta", "src/shared.ts")] }
impl.Bind(ref.component("cnet")) { code = [impl.glob("include/**"), impl.glob("csrc/**")] }
impl.Bind(ref.component("alpha").operation("alpha_op")) { code = [impl.symbol("alphaInner", "src/shared.ts")] }
impl.Bind(ref.component("beta").operation("beta_op")) { code = [impl.symbol("Beta::runInner", "src/shared.ts")] }
impl.Bind(ref.component("cnet").operation("net_open")) { code = [impl.symbol("net_open", "include/net.h")] }
"#,
            ),
        );

    let symbols = run_json(mixed.root(), &["challenge", "--symbols", "--json"], false);
    let names: Vec<_> = symbols["symbols"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["qualified"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"alpha") && !names.contains(&"connect") && !names.contains(&"Stray::run")
    );
    let beta = run_json(
        mixed.root(),
        &["challenge", "--symbols", "--component", "beta", "--json"],
        false,
    );
    let beta_names: Vec<&str> = beta["symbols"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["qualified"].as_str().unwrap())
        .collect();
    assert!(beta_names.contains(&"Beta::run") && !beta_names.contains(&"alpha"));

    let cnet = run_json(
        mixed.root(),
        &["challenge", "--symbols", "--component", "cnet", "--json"],
        false,
    );
    let cnet_names: Vec<&str> = cnet["symbols"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["qualified"].as_str().unwrap())
        .collect();
    assert!(cnet_names.contains(&"net_open_fast"));
}

fn obligation<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["evidence"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["entity"]["id"] == id)
        .unwrap_or_else(|| panic!("missing obligation `{id}` in {report:#}"))
}

#[test]
fn obligations_pin_drift_tracks_short_names_relocated_verifiers_and_repeated_labels() {
    let repo = rust_repo("pins");
    repo.write(
        "src/lib.rs",
        r#"
pub fn reload() -> bool { true }
pub fn export() -> bool { true }
pub fn check_a(x: i32) -> bool {
    // @ael-label guard
    x > 0
}
pub fn check_b(y: i32) -> bool {
    // @ael-label guard
    y > 0
}
#[cfg(test)]
mod tests {
    #[test] fn test_reload_ok() { assert!(super::reload()); }
    #[test] fn guard_works() { assert!(super::check_a(1) && super::check_b(1)); }
}
"#,
    )
    .write(
        "tests/relocated_a.rs",
        "#[test] fn test_relocated_ok() { assert_eq!(2 + 2, 4); }\n",
    )
    .with_kcl_mod("pins", &[])
    .spec(
        "system.k",
        &spec_kcl(
            r#"
ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(ref.component("core"), "reload") { title = "Reload", statement = "Reloads." }
ael.Operation(ref.component("core"), "export") { title = "Export", statement = "Exports." }
ael.Operation(ref.component("core"), "guard") { title = "Guard", statement = "Guards inputs." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("reload")) {
    code = [impl.symbol("reload")]
    verifiers = [impl.symbol("test_reload_ok")]
}
impl.Bind(ref.component("core").operation("export")) {
    code = [impl.symbol("export")]
    verifiers = [impl.symbol("test_relocated_ok")]
}
impl.Bind(ref.component("core").operation("guard")) {
    code = [impl.label("guard")]
    verifiers = [impl.symbol("guard_works")]
}
"#,
        ),
    );
    assert!(run(repo.root(), &["pin"], false).status.success());

    let clean = run_json(repo.root(), &["challenge", "--evidence", "--json"], false);
    assert_eq!(clean["evidence"]["total"], 0);

    // Drift signature + verifier body, relocate verifier file, and mutate one repeated code label.
    repo.write(
        "src/lib.rs",
        r#"
pub fn reload(strict: bool) -> bool { strict }
pub fn export() -> bool { true }
pub fn check_a(x: i32) -> bool {
    // @ael-label guard
    x > 0
}
pub fn check_b(y: i32) -> bool {
    // @ael-label guard
    y >= 10
}
#[cfg(test)]
mod tests {
    #[test] fn test_reload_ok() { assert!(!super::reload(false)); }
    #[test] fn guard_works() { assert!(super::check_a(1) && super::check_b(10)); }
}
"#,
    );
    repo.remove("tests/relocated_a.rs");
    repo.write(
        "tests/relocated_b.rs",
        "#[test] fn test_relocated_ok() { assert_eq!(2 + 2, 4); }\n",
    );

    let drifted = run_json(repo.root(), &["challenge", "--evidence", "--json"], false);
    assert_eq!(
        obligation(&drifted, "core::reload")["code_anchors"][0]["pin_state"],
        "drifted"
    );
    assert_eq!(
        obligation(&drifted, "core::reload")["verifiers"][0]["pin_state"],
        "drifted"
    );
    assert_eq!(
        obligation(&drifted, "core::export")["verifiers"][0]["pin_state"],
        "drifted"
    );
    assert_eq!(
        obligation(&drifted, "core::guard")["code_anchors"][0]["pin_state"],
        "drifted"
    );
}

#[test]
fn one_call_returns_every_matching_finding() {
    use std::fmt::Write as _;
    let repo = TestRepo::non_git();
    let mut source = String::from("pub fn serve_client() {}\n");
    let mut spec = String::from(
        r#"
ael.Component("client") { title = "Client", statement = "Client API." }
impl.Bind(ref.component("client")) { code = [impl.file("src/lib.rs")] }
ael.Operation(ref.component("client"), "serve") { title = "Serve", statement = "Serves clients." }
impl.Bind(ref.component("client").operation("serve")) { code = [impl.symbol("serve_client", "src/lib.rs")] }
"#,
    );
    for i in 0..25 {
        writeln!(source, "pub fn serve_client_{i}() {{}}").unwrap();
        repo.write(&format!("src/loose_{i}.rs"), "pub fn loose() {}\n");
        writeln!(spec, r#"ael.Invariant("claim_{i}") {{ title = "Claim", statement = "Claim {i}.", scope = [ref.component("client")] }}"#).unwrap();
    }
    repo.with_kcl_mod("client", &[])
        .write("src/lib.rs", &source)
        .spec("system.k", &spec_kcl(&spec));
    let report = assert_daemon_parity(repo.root(), &["challenge", "--json"]);
    let text = run_text(repo.root(), &["challenge"]);
    for (kind, count) in [("symbols", 25), ("boundaries", 25), ("evidence", 26)] {
        assert_eq!(
            report[kind]["items"].as_array().unwrap().len(),
            count,
            "{kind}"
        );
    }
    for i in 0..25 {
        for label in [
            format!("serve_client_{i}`"),
            format!("src/loose_{i}.rs`"),
            format!("invariant.claim_{i}`"),
        ] {
            assert!(text.contains(&label), "{label} missing from {text}");
        }
    }
}
