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
            .any(|r| r["file"] == "src/config/inner.rs" && r["precision"] == "same_file"),
        "expected same-file inline test note in {tests:?}"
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
    let daemon = run_json(
        repo.root(),
        &["scan", "--refs", "src/config/inner.rs#reload", "--json"],
        true,
    );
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
