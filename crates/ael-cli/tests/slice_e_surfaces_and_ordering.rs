use ael_testkit::TestRepo;
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Output};

fn run(cwd: &Path, args: &[&str], daemon: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
    if daemon {
        cmd.env_remove("AEL_NO_DAEMON");
    } else {
        cmd.env("AEL_NO_DAEMON", "1");
    }
    cmd.current_dir(cwd).args(args).output().unwrap()
}

fn run_json(cwd: &Path, args: &[&str], daemon: bool) -> Value {
    let out = run(cwd, args, daemon);
    assert!(
        out.status.success(),
        "command {args:?} failed ({:?}):\nstdout: {}\nstderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("valid JSON stdout")
}

fn daemon_socket(cwd: &Path) -> std::path::PathBuf {
    let status = run_json(cwd, &["serve", "--status", "--json"], true);
    assert_eq!(status["running"], true, "{status}");
    let socket = std::path::PathBuf::from(status["socket"].as_str().expect("daemon socket"));
    assert!(
        socket.exists(),
        "daemon socket should exist at {}",
        socket.display()
    );
    let daemon_json = socket.parent().expect("socket parent").join("daemon.json");
    assert!(
        daemon_json.is_file(),
        "daemon.json should exist beside socket"
    );
    socket
}

#[cfg(unix)]
fn uds_health(socket: &Path) -> Value {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;
    let mut stream = UnixStream::connect(socket).expect("connect to daemon UDS socket");
    let timeout = Some(Duration::from_secs(5));
    stream.set_read_timeout(timeout).unwrap();
    stream.set_write_timeout(timeout).unwrap();
    stream
        .write_all(b"GET /_daemon/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (_, body) = raw
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("malformed daemon health response: {raw}"));
    serde_json::from_str(body).expect("valid daemon health JSON")
}

fn kcl(body: &str) -> String {
    format!("import ael\nimport ael.impl\nimport ael.ref\n\n{body}")
}

fn replay_command(cwd: &Path, next: &str) -> Value {
    let mut parts = next.split_whitespace();
    assert_eq!(parts.next(), Some("ael"));
    let args: Vec<&str> = parts.collect();
    let mut args = args;
    args.push("--json");
    run_json(cwd, &args, false)
}

#[test]
fn anchors_orders_public_callables_first_and_keeps_private_visible() {
    // Callable-first ordering: public methods at the bottom appear on page 1 ahead of 25
    // non-public fields above them.
    let repo = TestRepo::non_git();
    repo.write("package.json", "{ \"name\": \"surface-order\" }\n");
    let mut ts = String::from("export class Client {\n");
    for i in 1..=25 {
        ts.push_str(&format!("  private field_{i:02}: number = {i};\n"));
    }
    for _ in 0..280 {
        ts.push('\n');
    }
    ts.push_str("  public request(): number { return 1; }\n");
    ts.push_str("  public fetch(): number { return 2; }\n");
    ts.push_str("}\n");
    repo.write("src/client.ts", &ts);

    let page1 = run_json(
        repo.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/client.ts",
            "--limit",
            "2",
            "--json",
        ],
        false,
    );
    let items = page1["declarations"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{page1:#}");
    let names: Vec<&str> = items
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"request") && names.contains(&"fetch"),
        "public methods must be on page 1 ahead of fields: {page1:#}"
    );
    assert_eq!(page1["declarations"]["total"], 28);

    // `private` callables remain visible; `pub(crate)` remains hidden with the existing hint.
    let vis = TestRepo::non_git();
    vis.write(
        "Cargo.toml",
        "[package]\nname = \"vis\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    vis.write(
        "src/lib.rs",
        "pub fn public_entry() -> i32 { private_helper() + internal_helper() }\nfn private_helper() -> i32 { 1 }\npub(crate) fn internal_helper() -> i32 { 2 }\n",
    );
    let report = run_json(
        vis.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/lib.rs",
            "--match",
            "helper",
            "--json",
        ],
        false,
    );
    let items = report["declarations"]["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|row| row["name"] == "private_helper" && row["visibility"] == "private"),
        "private callable must remain visible: {report:#}"
    );
    assert!(
        items.iter().all(|row| row["name"] != "internal_helper"),
        "pub(crate) must stay hidden by default: {report:#}"
    );
    assert_eq!(report["hidden_internal_declarations"], 1);
    let md = run(
        vis.root(),
        &[
            "scan",
            "--anchors",
            "--path",
            "src/lib.rs",
            "--match",
            "internal_helper",
        ],
        false,
    );
    assert!(
        String::from_utf8_lossy(&md.stdout)
            .contains("1 internal declaration hidden; pass `--internal`")
    );
}

#[test]
fn surfaces_tier1_api_family_matches_token_aligned_wrappers() {
    let repo = TestRepo::non_git();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"family\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub fn serve_client() -> i32 { 1 }
pub fn serve_client_with_ct() -> i32 { 2 }
fn serve_client_with_lifecycle_and_ct() -> i32 { 3 }

pub struct Peer;

impl Peer {
    pub fn send_request(&self) -> i32 { 4 }
    pub fn send_request_with_option(&self) -> i32 { 5 }
    fn send_request_with_option_and_subscription(&self) -> i32 { 6 }
}
"#,
    );
    repo.with_kcl_mod("family", &[]).spec(
        "system.k",
        &kcl(r#"
ael.Component("client") { title = "Client", statement = "Client API." }
ael.Operation(ref.component("client"), "serve") { title = "Serve", statement = "Serves clients." }
ael.Operation(ref.component("client"), "send") { title = "Send", statement = "Sends requests." }
impl.Bind(ref.component("client")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("client").operation("serve")) {
    code = [impl.symbol("serve_client_with_lifecycle_and_ct", "src/lib.rs")]
}
impl.Bind(ref.component("client").operation("send")) {
    code = [impl.symbol("Peer::send_request_with_option_and_subscription", "src/lib.rs")]
}
"#),
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "surfaces", "--json"],
        false,
    );
    let groups = report["surfaces"]["items"].as_array().unwrap();
    let candidates: Vec<&Value> = groups
        .iter()
        .flat_map(|group| group["candidates"].as_array().unwrap().iter())
        .collect();
    for expected in [
        "serve_client",
        "serve_client_with_ct",
        "Peer::send_request",
        "Peer::send_request_with_option",
    ] {
        let row = candidates
            .iter()
            .find(|row| row["qualified"] == expected)
            .unwrap_or_else(|| panic!("missing Tier 1 surface `{expected}` in {report:#}"));
        assert_eq!(row["tier"], "api_family", "{expected}: {row:#}");
    }
    assert!(
        candidates.iter().all(
            |row| row["qualified"] != "serve_client_with_lifecycle_and_ct"
                && row["qualified"] != "Peer::send_request_with_option_and_subscription"
        ),
        "operation-bound implementations must be excluded: {report:#}"
    );
}

#[test]
fn surfaces_tier2_modeled_receiver_scopes_go_packages_and_excludes_other_servers() {
    let repo = TestRepo::non_git();
    repo.write("go.mod", "module example.org/app\n\ngo 1.22\n");
    repo.write(
        "internal/server/evaluation/evaluation.go",
        "package evaluation\n\ntype Server struct{}\n\nfunc (s *Server) Boolean() bool { return true }\nfunc (s *Server) Batch() bool { return true }\n",
    );
    repo.write(
        "internal/server/evaluation/ofrep_bridge.go",
        "package evaluation\n\nfunc (s *Server) OFREPFlagEvaluation() bool { return true }\n",
    );
    repo.write(
        "internal/server/auth/server.go",
        "package auth\n\ntype Server struct{}\n\nfunc (s *Server) Ping() bool { return true }\n",
    );
    repo.with_kcl_mod("goserver", &[]).spec(
        "system.k",
        &kcl(r#"
ael.Component("server") { title = "Server", statement = "Evaluation server." }
ael.Operation(ref.component("server"), "Boolean") { title = "Boolean", statement = "Evaluates booleans." }
impl.Bind(ref.component("server")) { code = [impl.glob("internal/server/**")] }
impl.Bind(ref.component("server").operation("Boolean")) {
    code = [impl.symbol("Server::Boolean", "internal/server/evaluation/evaluation.go")]
}
"#),
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "surfaces", "--json"],
        false,
    );
    let groups = report["surfaces"]["items"].as_array().unwrap();
    let server_group = groups
        .iter()
        .find(|group| group["receiver"] == "Server")
        .unwrap_or_else(|| panic!("expected Server receiver group in {report:#}"));
    let candidates = server_group["candidates"].as_array().unwrap();
    for expected in ["Server::Batch", "Server::OFREPFlagEvaluation"] {
        let row = candidates
            .iter()
            .find(|row| row["qualified"] == expected)
            .unwrap_or_else(|| panic!("missing Tier 2 surface `{expected}` in {report:#}"));
        assert_eq!(row["tier"], "modeled_receiver", "{expected}: {row:#}");
    }
    assert!(
        candidates
            .iter()
            .all(|row| row["qualified"] != "Server::Ping"),
        "unrelated Server in another package must not surface: {report:#}"
    );
    assert_eq!(server_group["component"], "server");
}

#[test]
fn surfaces_tier4_separation_exclusions_and_non_blocking_check() {
    let repo = TestRepo::non_git();
    repo.write(
        "src/server.c",
        r#"
int handle_request(void) { return 1; }
int helper_one(void) { return 2; }
int helper_two(void) { return 3; }
int already_bound(void) { return 4; }
"#,
    );
    repo.write(
        "src/server_test.c",
        "int test_surface_ignored(void) { return 0; }\n",
    );
    repo.write("src/glob/util.c", "int glob_fn(void) { return 5; }\n");
    repo.with_kcl_mod("csurface", &[]).spec(
        "system.k",
        &kcl(r#"
ael.Component("server") { title = "Server", statement = "Request server." }
ael.Component("glob_only") { title = "Glob only", statement = "Owned by glob only." }
ael.Operation(ref.component("server"), "handle") { title = "Handle", statement = "Handles requests." }
impl.Bind(ref.component("server")) {
    code = [
        impl.glob("src/server.c"),
        impl.symbol("already_bound", "src/server.c"),
    ]
}
impl.Bind(ref.component("glob_only")) { code = [impl.glob("src/glob/**")] }
impl.Bind(ref.component("server").operation("handle")) {
    code = [impl.symbol("handle_request", "src/server.c")]
}
"#),
    );

    let report = run_json(
        repo.root(),
        &["vet", "--section", "surfaces", "--json"],
        false,
    );
    let groups = report["surfaces"]["items"].as_array().unwrap();
    let candidates: Vec<&Value> = groups
        .iter()
        .flat_map(|group| group["candidates"].as_array().unwrap().iter())
        .collect();
    for expected in ["helper_one", "helper_two"] {
        let row = candidates
            .iter()
            .find(|row| row["qualified"] == expected)
            .unwrap_or_else(|| panic!("missing Tier 4 surface `{expected}` in {report:#}"));
        assert_eq!(row["tier"], "anchored_file_free", "{expected}: {row:#}");
    }
    for excluded in [
        "handle_request",
        "already_bound",
        "test_surface_ignored",
        "glob_fn",
    ] {
        assert!(
            candidates.iter().all(|row| row["qualified"] != excluded),
            "`{excluded}` must not be a surface candidate: {report:#}"
        );
    }

    // Advisory only: `ael check --strict` must not report surfaces or change exit behavior.
    let check = run(repo.root(), &["check", "--strict"], false);
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
    assert!(
        !combined.contains("surface") && !combined.contains("helper_one"),
        "surfaces must never affect `ael check`: {combined}"
    );
}

#[test]
fn surfaces_paginate_replay_and_match_uds_daemon() {
    let repo = TestRepo::non_git();
    for (idx, name) in ["alpha", "beta", "gamma"].iter().enumerate() {
        let file = format!("src/{name}/lib.rs");
        repo.write(
            &file,
            &format!(
                "pub fn {name}_entry() -> i32 {{ {} }}\npub fn {name}_entry_with() -> i32 {{ {} }}\npub fn {name}_entry_extra() -> i32 {{ {} }}\npub fn {name}_entry_more() -> i32 {{ {} }}\npub fn {name}_entry_with_option() -> i32 {{ {} }}\n",
                idx + 1,
                idx + 2,
                idx + 3,
                idx + 4,
                idx + 10
            ),
        );
    }
    repo.write(
        "src/lib.rs",
        "pub mod alpha;\npub mod beta;\npub mod gamma;\n",
    );
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"pages\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.with_kcl_mod("pages", &[]).spec(
        "system.k",
        &kcl(r#"
ael.Component("alpha") { title = "Alpha", statement = "Alpha." }
ael.Component("beta") { title = "Beta", statement = "Beta." }
ael.Component("gamma") { title = "Gamma", statement = "Gamma." }
ael.Operation(ref.component("alpha"), "entry") { title = "Entry", statement = "Alpha entry." }
ael.Operation(ref.component("beta"), "entry") { title = "Entry", statement = "Beta entry." }
ael.Operation(ref.component("gamma"), "entry") { title = "Entry", statement = "Gamma entry." }
impl.Bind(ref.component("alpha")) { code = [impl.glob("src/alpha/**")] }
impl.Bind(ref.component("beta")) { code = [impl.glob("src/beta/**")] }
impl.Bind(ref.component("gamma")) { code = [impl.glob("src/gamma/**")] }
impl.Bind(ref.component("alpha").operation("entry")) {
    code = [impl.symbol("alpha_entry_with_option", "src/alpha/lib.rs")]
}
impl.Bind(ref.component("beta").operation("entry")) {
    code = [impl.symbol("beta_entry_with_option", "src/beta/lib.rs")]
}
impl.Bind(ref.component("gamma").operation("entry")) {
    code = [impl.symbol("gamma_entry_with_option", "src/gamma/lib.rs")]
}
"#),
    );

    let page1 = run_json(
        repo.root(),
        &["vet", "--section", "surfaces", "--limit", "2", "--json"],
        false,
    );
    assert_eq!(page1["surfaces"]["total"], 3, "{page1:#}");
    assert_eq!(page1["surfaces"]["items"].as_array().unwrap().len(), 2);
    let next = page1["surfaces"]["next_command"]
        .as_str()
        .unwrap_or_else(|| panic!("expected surfaces continuation: {page1:#}"));
    assert!(
        next.contains("--section surfaces")
            && next.contains("--offset 2")
            && next.contains("--limit 2"),
        "{next}"
    );
    let replayed = replay_command(repo.root(), next);
    assert_eq!(replayed["surfaces"]["offset"], 2);
    assert_eq!(replayed["surfaces"]["items"].as_array().unwrap().len(), 1);

    let offset = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "surfaces",
            "--offset",
            "1",
            "--limit",
            "1",
            "--json",
        ],
        false,
    );
    assert_eq!(offset["surfaces"]["offset"], 1);
    assert_eq!(offset["surfaces"]["items"].as_array().unwrap().len(), 1);

    let unlimited = run_json(
        repo.root(),
        &["vet", "--section", "surfaces", "--limit", "0", "--json"],
        false,
    );
    assert_eq!(unlimited["surfaces"]["items"].as_array().unwrap().len(), 3);
    assert!(unlimited["surfaces"]["next_command"].is_null());

    // Default compact summary shows top groups, previews, +N more, and section hint.
    let summary = run(repo.root(), &["vet"], false);
    let md = String::from_utf8_lossy(&summary.stdout);
    assert!(md.contains("## Public surfaces for review"), "{md}");
    assert!(md.contains("ael vet --section surfaces"), "{md}");
    assert!(md.contains("+3 more"), "{md}");

    // Genuine UDS daemon parity on `vet --section surfaces --json`.
    let _warm = run_json(repo.root(), &["map", "--json"], true);
    let socket = daemon_socket(repo.root());
    #[cfg(unix)]
    let before = uds_health(&socket)["rpc_count"]
        .as_u64()
        .expect("rpc_count");
    let daemon = {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ael"));
        cmd.env_remove("AEL_NO_DAEMON")
            .env("AEL_REQUIRE_DAEMON", "1")
            .current_dir(repo.root())
            .args(["vet", "--section", "surfaces", "--json"]);
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "daemon vet failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).expect("valid JSON stdout")
    };
    #[cfg(unix)]
    {
        let after = uds_health(&socket)["rpc_count"]
            .as_u64()
            .expect("rpc_count");
        assert!(
            after > before,
            "surfaces CLI call must dispatch over UDS RPC (before={before}, after={after})"
        );
    }
    let local = run_json(
        repo.root(),
        &["vet", "--section", "surfaces", "--json"],
        false,
    );
    let _ = run(repo.root(), &["serve", "--stop"], true);
    assert_eq!(local, daemon);
}

#[test]
fn surfaces_respect_symbol_owners_under_component_focus_and_scope_c_prototype_dedup() {
    let repo = TestRepo::new();
    repo.write("package.json", "{ \"name\": \"mixed_c\" }\n");
    // TypeScript function named `connect` must NOT suppress an unrelated C prototype named `connect`.
    // Mixed-owner `src/shared.ts`: `alpha` owns the file glob; `beta` owns `class Beta` (inheriting onto `Beta::run_inner` & `Beta::run`).
    repo.write(
        "src/shared.ts",
        r#"
export function connect(): boolean { return true; }
export function alphaInner(): boolean { return true; }
export function alpha(): boolean { return alphaInner(); }
export class Beta {
    runInner(): boolean { return true; }
    run(): boolean { return this.runInner(); }
}
"#,
    );
    // C header with anchored prototype + sibling prototype `connect`; an unanchored C file also defines `connect`.
    repo.write("include/net.h", "int net_open(void);\nint connect(void);\n");
    repo.write("csrc/unanchored.c", "int connect(void) { return 0; }\n");

    repo.with_kcl_mod("mixed_c", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref

ael.Component("alpha") {
    title = "Alpha"
    statement = "Owns default file and alpha symbols."
}
ael.Component("beta") {
    title = "Beta"
    statement = "Symbol-level owner for class Beta in the shared file."
}
ael.Component("cnet") {
    title = "C Net"
    statement = "C networking headers and sources."
}
ael.Operation(ref.component("alpha"), "alpha_op") {
    title = "Alpha op"
    statement = "Runs alpha."
}
ael.Operation(ref.component("beta"), "beta_op") {
    title = "Beta op"
    statement = "Runs beta."
}
ael.Operation(ref.component("cnet"), "net_open") {
    title = "Open net"
    statement = "Opens network."
}

impl.Bind(ref.component("alpha")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("beta")) {
    code = [impl.symbol("Beta", "src/shared.ts")]
}
impl.Bind(ref.component("cnet")) { code = [impl.glob("include/**"), impl.glob("csrc/**")] }
impl.Bind(ref.component("alpha").operation("alpha_op")) {
    code = [impl.symbol("alphaInner", "src/shared.ts")]
}
impl.Bind(ref.component("beta").operation("beta_op")) {
    code = [impl.symbol("Beta::runInner", "src/shared.ts")]
}
impl.Bind(ref.component("cnet").operation("net_open")) {
    code = [impl.symbol("net_open", "include/net.h")]
}
"#,
    );

    // Focusing `--component beta` MUST surface `Beta::run` (inherited from symbol-owned `class Beta`) even though `src/shared.ts` glob belongs to `alpha`.
    let beta_only = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "surfaces",
            "--component",
            "beta",
            "--json",
        ],
        false,
    );
    let beta_cands: Vec<&str> = beta_only["surfaces"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["candidates"].as_array().unwrap())
        .map(|c| c["qualified"].as_str().unwrap())
        .collect();
    assert!(
        beta_cands.contains(&"Beta::run"),
        "symbol-owned `Beta::run` must appear under `--component beta`: {beta_only:#}"
    );
    assert!(
        !beta_cands.contains(&"alpha"),
        "alpha-owned symbol must not leak into `--component beta`: {beta_only:#}"
    );

    // Focusing `--component cnet` MUST keep `connect` prototype in `include/net.h` (not suppressed by Rust `connect` or unanchored `csrc/unanchored.c`).
    let cnet_only = run_json(
        repo.root(),
        &[
            "vet",
            "--section",
            "surfaces",
            "--component",
            "cnet",
            "--json",
        ],
        false,
    );
    let cnet_cands: Vec<&str> = cnet_only["surfaces"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["candidates"].as_array().unwrap())
        .map(|c| c["qualified"].as_str().unwrap())
        .collect();
    assert!(
        cnet_cands.contains(&"connect"),
        "C prototype `connect` must not be erased by Rust `connect` or unanchored C file: {cnet_only:#}"
    );
}
