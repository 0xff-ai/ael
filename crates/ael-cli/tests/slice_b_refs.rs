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

#[test]
fn rust_refs_follows_pub_use_aliases_inline_and_external_tests_and_outgoing() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"svc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/config/inner.rs",
        r#"
pub fn reload() -> bool { true }

#[cfg(test)]
mod tests {
    #[test]
    fn reload_unit() {
        assert!(super::reload());
    }
}
"#,
    );
    repo.write("src/config/mod.rs", "mod inner;\npub use inner::reload;\n");
    repo.write(
        "src/admin.rs",
        r#"
use crate::config::reload as reload_cfg;

pub fn handle() -> bool { reload_cfg() }

#[cfg(test)]
mod inline_tests {
    use crate::config::reload;
    #[test]
    fn admin_check() { assert!(reload()); }
}
"#,
    );
    repo.write("src/lib.rs", "pub mod config;\npub mod admin;\n");
    repo.write(
        "tests/it_reload.rs",
        "use svc::config::reload;\n#[test]\nfn it_works() { assert!(reload()); }\n",
    );

    let report = run_json(
        repo.root(),
        &[
            "scan",
            "--refs",
            "src/config/inner.rs#reload",
            "--direction",
            "both",
            "--json",
        ],
        false,
    );
    assert_eq!(report["target"]["kind"], "symbol");
    assert_eq!(report["target"]["file"], "src/config/inner.rs");
    assert_eq!(report["target"]["import_precision"], "symbol_reexport");

    let prod = report["incoming_production"]["items"].as_array().unwrap();
    let admin = prod
        .iter()
        .find(|r| r["file"] == "src/admin.rs")
        .expect("expected src/admin.rs production importer");
    assert_eq!(admin["local_alias"], "reload_cfg");
    assert_eq!(admin["route_kind"], "reexport");
    assert_eq!(admin["first_hop"]["file"], "src/config/mod.rs");

    let tests = report["incoming_tests"]["items"].as_array().unwrap();
    assert!(
        tests.iter().any(|r| r["file"] == "tests/it_reload.rs"),
        "expected external test importer in {tests:?}"
    );
    assert!(
        tests
            .iter()
            .any(|r| r["file"] == "src/admin.rs" && r["is_test"] == true),
        "expected inline #[cfg(test)] importer from src/admin.rs in {tests:?}"
    );
    assert!(
        tests
            .iter()
            .all(|r| !(r["file"] == "src/config/inner.rs" && r["precision"] == "same_file")),
        "same-file tests must not be mixed into incoming import references: {tests:?}"
    );
    let same_file = report["same_file_tests"].as_array().unwrap();
    assert!(
        same_file
            .iter()
            .any(|r| r["file"] == "src/config/inner.rs" && r["precision"] == "same_file"),
        "expected same-file proximity hint in {same_file:?}"
    );

    // Outgoing refs for `src/admin.rs#handle` are marked `file_scoped: true`.
    let out_rep = run_json(
        repo.root(),
        &[
            "scan",
            "--refs",
            "src/admin.rs#handle",
            "--direction",
            "out",
            "--json",
        ],
        false,
    );
    let out_items = out_rep["outgoing"]["items"].as_array().unwrap();
    assert!(
        out_items
            .iter()
            .any(|r| r["file"] == "src/config/inner.rs" && r["file_scoped"] == true),
        "expected file_scoped outgoing ref to reload.rs: {out_items:?}"
    );

    // Genuine UDS daemon parity on `--refs`.
    repo.with_kcl_mod("svc", &[]).spec(
        "system.k",
        r#"import ael
import ael.impl
import ael.ref
ael.Component("config") { title = "Config", statement = "Manages config." }
ael.Component("admin") { title = "Admin", statement = "Handles admin.", uses = [ref.component("config")] }
impl.Bind(ref.component("config")) { code = [impl.glob("src/config/**")] }
impl.Bind(ref.component("admin")) { code = [impl.file("src/admin.rs"), impl.file("src/lib.rs")] }
"#,
    );
    let local = run_json(
        repo.root(),
        &["scan", "--refs", "src/config/inner.rs#reload", "--json"],
        false,
    );
    let _warm = run_json(repo.root(), &["map", "--json"], true);
    let socket = daemon_socket(repo.root());
    #[cfg(unix)]
    let before = uds_health(&socket)["rpc_count"]
        .as_u64()
        .expect("rpc_count");
    let daemon = run_json(
        repo.root(),
        &["scan", "--refs", "src/config/inner.rs#reload", "--json"],
        true,
    );
    #[cfg(unix)]
    {
        let after = uds_health(&socket)["rpc_count"]
            .as_u64()
            .expect("rpc_count");
        assert!(
            after > before,
            "refs CLI call must dispatch over UDS RPC (before={before}, after={after})"
        );
    }
    let _ = run(repo.root(), &["serve", "--stop"], true);
    assert_eq!(local, daemon);
    assert_eq!(
        daemon["target"]["owners"],
        serde_json::json!(["component.config"])
    );
}

#[test]
fn typescript_go_c_cuda_honesty_limits_and_exit_2_ambiguity() {
    // TypeScript barrel + type-only import + ambiguity.
    let ts = TestRepo::new();
    ts.write("package.json", "{\"name\":\"web\"}\n");
    ts.write("src/host.ts", "export interface Host { id: string }\nexport function makeHost(): Host { return { id: '1' }; }\n");
    ts.write(
        "src/index.ts",
        "export { makeHost as publicHost, type Host } from './host';\n",
    );
    ts.write(
        "src/consumer.ts",
        "import type { Host } from './index';\nimport { publicHost } from './index';\nexport const h: Host = publicHost();\n",
    );
    ts.write("src/dup_a.ts", "export function collide() { return 1; }\n");
    ts.write("src/dup_b.ts", "export function collide() { return 2; }\n");

    let ts_rep = run_json(
        ts.root(),
        &["scan", "--refs", "src/host.ts#Host", "--json"],
        false,
    );
    let prod = ts_rep["incoming_production"]["items"].as_array().unwrap();
    assert!(
        prod.iter()
            .any(|r| r["file"] == "src/consumer.ts" && r["type_only"] == true),
        "expected type_only consumer in {prod:?}"
    );

    // Ambiguous bare symbol exits 2 with qualified candidates.
    let amb = run(ts.root(), &["scan", "--refs", "collide"], false);
    assert_eq!(amb.status.code(), Some(2));
    let amb_err = String::from_utf8_lossy(&amb.stderr);
    assert!(amb_err.contains("src/dup_a.ts#collide") && amb_err.contains("src/dup_b.ts#collide"));

    // Missing target exits 2.
    let missing = run(ts.root(), &["scan", "--refs", "does_not_exist"], false);
    assert_eq!(missing.status.code(), Some(2));

    // Go same-package empty-result caveat is ALWAYS surfaced even with 0 importers.
    let go = TestRepo::new();
    go.write("go.mod", "module example.com/app\n\ngo 1.22\n");
    go.write("pkg/a.go", "package pkg\nfunc Helper() int { return 1 }\n");
    go.write(
        "pkg/b.go",
        "package pkg\nfunc Caller() int { return Helper() }\n",
    );
    let go_rep = run_json(
        go.root(),
        &["scan", "--refs", "pkg/a.go#Helper", "--json"],
        false,
    );
    assert_eq!(go_rep["incoming_production"]["total"], 0);
    let limits = go_rep["honesty"]["known_limits"].as_array().unwrap();
    assert!(
        limits
            .iter()
            .any(|l| l.as_str().unwrap().contains("same-package")),
        "Go empty refs must surface same-package caveat: {limits:?}"
    );

    // C transitive `#include` preserves route_kind = transitive_include.
    let c = TestRepo::new();
    c.write("src/leaf.h", "int leaf_fn(void);\n");
    c.write("src/mid.h", "#include \"leaf.h\"\n");
    c.write(
        "src/main.c",
        "#include \"mid.h\"\nint main(void) { return leaf_fn(); }\n",
    );
    let c_rep = run_json(c.root(), &["scan", "--refs", "src/leaf.h", "--json"], false);
    let c_prod = c_rep["incoming_production"]["items"].as_array().unwrap();
    assert!(
        c_prod
            .iter()
            .any(|r| r["file"] == "src/main.c" && r["route_kind"] == "transitive_include"),
        "expected transitive_include on C: {c_prod:?}"
    );

    // CUDA reports unsupported_language: true even when 0 imports exist.
    let cuda = TestRepo::new();
    cuda.with_kcl_mod("gpu", &[]);
    cuda.write(
        ".ael/kcl.mod",
        "[package]\nname = \"gpu\"\nversion = \"0.1.0\"\n\n[ael]\nexperimental = [\"lang:cuda\"]\n",
    );
    cuda.write("kernels/vec.cu", "__global__ void add_vec() {}\n");
    let cuda_rep = run_json(
        cuda.root(),
        &["scan", "--refs", "kernels/vec.cu#add_vec", "--json"],
        false,
    );
    assert_eq!(cuda_rep["honesty"]["unsupported_language"], true);
    assert_eq!(cuda_rep["honesty"]["target_language_precision"], "none");
}

#[test]
fn refs_rejects_go_leaf_name_collisions_and_labels_c_include_precision() {
    let go = TestRepo::new();
    go.write("go.mod", "module example.com/app\n\ngo 1.22\n");
    go.write(
        "pkg/store/client.go",
        "package store\n\ntype Client struct{}\n\nfunc (c Client) Get() int { return 1 }\n",
    );
    go.write(
        "pkg/app/app.go",
        "package app\n\nimport \"example.com/app/store\"\n\nfunc Use() int { return store.Get() }\n",
    );
    let go_rep = run_json(
        go.root(),
        &[
            "scan",
            "--refs",
            "pkg/store/client.go#Client::Get",
            "--json",
        ],
        false,
    );
    assert_eq!(
        go_rep["incoming_production"]["total"], 0,
        "store.Get must not match Client::Get: {go_rep:#}"
    );

    let c = TestRepo::new();
    c.write("src/leaf.h", "int leaf_fn(void);\n");
    c.write("src/mid.h", "#include \"leaf.h\"\n");
    c.write(
        "src/main.c",
        "#include \"mid.h\"\nint main(void) { return leaf_fn(); }\n",
    );
    let mid_rep = run_json(c.root(), &["scan", "--refs", "src/mid.h", "--json"], false);
    let mid_rows = mid_rep["incoming_production"]["items"].as_array().unwrap();
    let direct = mid_rows
        .iter()
        .find(|row| row["file"] == "src/main.c")
        .expect("direct include of mid.h");
    assert_eq!(direct["precision"], "direct_include", "{direct:?}");
    assert_eq!(direct["route_kind"], "direct", "{direct:?}");

    let leaf_rep = run_json(c.root(), &["scan", "--refs", "src/leaf.h", "--json"], false);
    let leaf_rows = leaf_rep["incoming_production"]["items"].as_array().unwrap();
    let transitive = leaf_rows
        .iter()
        .find(|row| row["file"] == "src/main.c")
        .expect("transitive include of leaf.h");
    assert_eq!(
        transitive["precision"], "transitive_include",
        "{transitive:?}"
    );
    assert_eq!(
        transitive["route_kind"], "transitive_include",
        "{transitive:?}"
    );
}

#[test]
fn refs_keeps_unrelated_same_file_tests_out_of_incoming_imports() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"isolated\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        "pub fn target() -> i32 { 1 }\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn unrelated() { assert_eq!(2 + 2, 4); }\n}\n",
    );
    let report = run_json(
        repo.root(),
        &["scan", "--refs", "src/lib.rs#target", "--json"],
        false,
    );
    let tests = report["incoming_tests"]["items"].as_array().unwrap();
    assert!(
        tests.iter().all(|row| row["file"] != "src/lib.rs"),
        "unrelated inline test must not be an incoming import consumer: {tests:?}"
    );
    assert_eq!(report["incoming_tests"]["total"], 0);
}

#[test]
fn refs_direction_both_does_not_double_count_target_imports() {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"dedup\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write("src/lib.rs", "pub mod config;\npub mod admin;\n");
    repo.write("src/config/mod.rs", "pub fn reload() -> bool { true }\n");
    repo.write(
        "src/admin.rs",
        "use crate::config::reload;\n\npub fn handle() -> bool { reload() }\n",
    );
    let report = run_json(
        repo.root(),
        &[
            "scan",
            "--refs",
            "src/admin.rs",
            "--direction",
            "both",
            "--json",
        ],
        false,
    );
    let counts = &report["honesty"]["resolution_counts"];
    assert_eq!(
        counts["resolved_symbol"], 1,
        "target file imports must be counted once under --direction both: {counts:?}"
    );
    assert_eq!(counts["resolved_file"], 0, "{counts:?}");
}
