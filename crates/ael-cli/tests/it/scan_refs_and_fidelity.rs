use ael_testkit::TestRepo;

use crate::{assert_daemon_parity, run, run_json, run_text, rust_repo, spec_kcl};

#[test]
fn refs_follows_rust_reexports_aliases_tests_directions_and_daemon_parity() {
    let repo = rust_repo("svc");
    repo.write(
        "src/config/inner.rs",
        "pub fn reload() -> bool { true }\n#[cfg(test)] mod t { #[test] fn reload_unit() { assert!(super::reload()); } }\n",
    )
    .write("src/config/mod.rs", "mod inner;\npub use inner::reload;\n")
    .write(
        "src/admin.rs",
        "use crate::config::reload as reload_cfg;\npub fn handle() -> bool { reload_cfg() }\n#[cfg(test)] mod t { use crate::config::reload; #[test] fn admin_check() { assert!(reload()); } }\n",
    )
    .write("src/lib.rs", "pub mod config;\npub mod admin;\n")
    .write(
        "tests/it_reload.rs",
        "use svc::config::reload;\n#[test] fn it_works() { assert!(reload()); }\n",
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
    assert_eq!(report["target"]["import_precision"], "symbol_reexport");

    let admin = report["incoming_production"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["file"] == "src/admin.rs")
        .expect("admin importer");
    assert_eq!(admin["local_alias"], "reload_cfg");
    assert_eq!(admin["route_kind"], "reexport");
    assert_eq!(admin["first_hop"]["file"], "src/config/mod.rs");

    let tests = report["incoming_tests"]["items"].as_array().unwrap();
    assert!(tests.iter().any(|r| r["file"] == "tests/it_reload.rs"));
    assert!(
        tests
            .iter()
            .any(|r| r["file"] == "src/admin.rs" && r["is_test"] == true)
    );
    assert!(report.get("same_file_tests").is_none());
    assert!(tests.iter().all(|r| r["file"] != "src/config/inner.rs"));

    // Outgoing refs are file-scoped, and `--direction both` counts target imports once.
    let out = run_json(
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
    assert!(
        out["outgoing"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["file"] == "src/config/inner.rs" && r["file_scoped"] == true)
    );
    let in_file = run_json(
        repo.root(),
        &[
            "scan",
            "--refs",
            "src/admin.rs",
            "--direction",
            "in",
            "--json",
        ],
        false,
    );
    let both_file = run_json(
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
    assert_eq!(
        both_file["honesty"]["resolution_counts"],
        in_file["honesty"]["resolution_counts"]
    );

    // Daemon parity with owners attached.
    repo.with_kcl_mod("svc", &[]).spec(
        "system.k",
        &spec_kcl(
            r#"
ael.Component("config") { title = "Config", statement = "Manages config." }
ael.Component("admin") { title = "Admin", statement = "Handles admin.", uses = [ref.component("config")] }
impl.Bind(ref.component("config")) { code = [impl.glob("src/config/**")] }
impl.Bind(ref.component("admin")) { code = [impl.file("src/admin.rs"), impl.file("src/lib.rs")] }
"#,
        ),
    );
    let daemon = assert_daemon_parity(
        repo.root(),
        &["scan", "--refs", "src/config/inner.rs#reload", "--json"],
    );
    assert_eq!(
        daemon["target"]["owners"],
        serde_json::json!(["component.config"])
    );
}

#[test]
fn refs_handles_ts_barrels_enclosing_types_go_c_cuda_honesty_and_ambiguity() {
    // TypeScript barrels, type-only imports, enclosing-type method leads, namespace fallbacks, and exit 2 ambiguity.
    let ts = TestRepo::non_git();
    ts.write("package.json", "{\"name\":\"web\"}\n")
        .write(
            "src/host.ts",
            "export interface Host { id: string }\nexport class Hono { request() {} }\nexport function request() {}\n",
        )
        .write("src/index.ts", "export { type Host } from './host';\n")
        .write("src/consumer.ts", "import type { Host } from './index';\nexport type H = Host;\n")
        .write("src/app.ts", "import { Hono } from './host';\nnew Hono().request();\n")
        .write("src/other.ts", "import { request } from './host';\nrequest();\n")
        .write("src/ns.ts", "import * as api from './host';\nnew api.Hono().request();\n")
        .write("src/dup_a.ts", "export function collide() { return 1; }\n")
        .write("src/dup_b.ts", "export function collide() { return 2; }\n");

    let host = run_json(
        ts.root(),
        &["scan", "--refs", "src/host.ts#Host", "--json"],
        false,
    );
    assert!(
        host["incoming_production"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["file"] == "src/consumer.ts" && r["type_only"] == true)
    );

    let method = run_json(
        ts.root(),
        &["scan", "--refs", "Hono::request", "--json"],
        false,
    );
    let incoming = method["incoming_production"]["items"].as_array().unwrap();
    assert!(
        incoming
            .iter()
            .any(|r| r["file"] == "src/app.ts" && r["precision"] == "enclosing_type")
    );
    assert!(
        incoming
            .iter()
            .any(|r| r["file"] == "src/ns.ts" && r["precision"] == "file_fallback")
    );
    assert!(
        method["file_leads"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["file"] == "src/other.ts")
    );

    let amb = run(ts.root(), &["scan", "--refs", "collide"], false);
    assert_eq!(amb.status.code(), Some(2));
    let err = String::from_utf8_lossy(&amb.stderr);
    assert!(err.contains("src/dup_a.ts#collide") && err.contains("src/dup_b.ts#collide"));
    assert_eq!(
        run(ts.root(), &["scan", "--refs", "missing"], false)
            .status
            .code(),
        Some(2)
    );

    // Go same-package honesty caveat and leaf-name collision rejection.
    let go = TestRepo::non_git();
    go.write("go.mod", "module example.com/app\n\ngo 1.22\n")
        .write(
            "pkg/store/client.go",
            "package store\ntype Client struct{}\nfunc (c Client) Get() int { return 1 }\n",
        )
        .write(
            "pkg/app/app.go",
            "package app\nimport \"example.com/app/store\"\nfunc Use() int { return store.Get() }\n",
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
    assert_eq!(go_rep["incoming_production"]["total"], 0);
    assert!(
        go_rep["honesty"]["known_limits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l.as_str().unwrap().contains("same-package"))
    );

    // C direct vs transitive `#include` precision.
    let c = TestRepo::non_git();
    c.write("src/leaf.h", "int leaf_fn(void);\n")
        .write("src/mid.h", "#include \"leaf.h\"\n")
        .write(
            "src/main.c",
            "#include \"mid.h\"\nint main(void) { return leaf_fn(); }\n",
        );
    let direct = run_json(c.root(), &["scan", "--refs", "src/mid.h", "--json"], false);
    assert_eq!(
        direct["incoming_production"]["items"][0]["precision"],
        "direct_include"
    );
    let transitive = run_json(c.root(), &["scan", "--refs", "src/leaf.h", "--json"], false);
    assert_eq!(
        transitive["incoming_production"]["items"][0]["precision"],
        "transitive_include"
    );

    // CUDA reports unsupported_language even with 0 imports.
    let cuda = TestRepo::non_git();
    cuda.with_kcl_mod("gpu", &[]).write(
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
}

#[test]
fn fidelity_splits_parse_recovery_lowering_and_validates_ts_grammar_and_exports() {
    // 3-way split: syntax recovery + lowering issue (invalid UTF-8) + missing relative import vs CSS asset allowlist.
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("web", &[]).write(
        ".ael/kcl.mod",
        "[package]\nname = \"web\"\nversion = \"0.1.0\"\n\n[ael]\nignore = [\"**/*.js\", \"src/gen.ts\"]\n",
    );
    repo.write("package.json", "{\"name\":\"web\"}\n")
        .write("src/gen.ts", "export const g = 1;\n")
        .write(
            "src/app.ts",
            "import './styles.css';\nimport { g } from './gen';\nimport { nope } from './missing';\nexport const v = [g, nope];\n",
        )
        .write(
            "src/recovered.ts",
            "export function kept(): number { return 1; }\nexport function broken( { const x = ; }\n",
        )
        .write_bytes("src/lossy.ts", b"// caf\xe9\nexport const lossy = 1;\n");

    let report = run_json(
        repo.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(report["fidelity"]["parse_failed_files"], 0);
    assert_eq!(report["fidelity"]["syntax_recovered_files"], 1);
    assert_eq!(report["fidelity"]["lowering_issue_files"], 1);
    assert_eq!(
        report["fidelity"]["import_resolution"]["unresolved_internal"],
        1
    );
    assert_eq!(report["fidelity"]["partial"], true);

    let scan_md = run_text(repo.root(), &["scan"]);
    assert!(scan_md.contains("! Partial index:"));
    assert!(scan_md.contains("**Fidelity:** partial — typescript (symbol + re-export)"));

    // Clean TypeScript overloads, `export type *`, JSX ampersand, and `export { Hono }` visibility.
    let clean = TestRepo::non_git();
    clean
        .write("package.json", "{\"name\":\"clean-ts\"}\n")
        .write(
            "src/overloads.ts",
            "interface A {\n  <T>(x: T): T\n  <T>(): T\n}\nexport interface AfterOverloads {}\n",
        )
        .write("src/types.ts", "export interface Foo { x: number; }\n")
        .write("src/facade.ts", "export type * from './types';\n")
        .write("src/Prefs.tsx", "export default function Prefs() { return <h3>Date & Time</h3> }")
        .write(
            "src/hono.ts",
            "class Hono {\n  request() {}\n  #dispatch() {}\n  private _basePath = '';\n}\nexport { Hono as HonoBase };\n",
        );

    let clean_fid = run_json(
        clean.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(clean_fid["fidelity"]["partial"], false, "{clean_fid:#}");
    assert_eq!(clean_fid["fidelity"]["unparsed_files"], 0);

    let anchors = run_json(
        clean.root(),
        &["scan", "--anchors", "--path", "src/hono.ts", "--json"],
        false,
    );
    let decls = anchors["declarations"]["items"].as_array().unwrap();
    let vis = |q: &str| {
        decls.iter().find(|r| r["qualified"] == q).unwrap()["visibility"]
            .as_str()
            .unwrap()
    };
    assert_eq!(vis("Hono"), "pub");
    assert_eq!(vis("Hono::request"), "pub");
    assert_ne!(vis("Hono::#dispatch"), "pub");
    assert_ne!(vis("Hono::_basePath"), "pub");

    // Disabled experimental language triggers partial index cleanly.
    clean.write("contracts/Vault.sol", "contract Vault { uint256 x; }\n");
    let disabled = run_json(
        clean.root(),
        &["scan", "--section", "fidelity", "--json"],
        false,
    );
    assert_eq!(disabled["fidelity"]["partial"], true);
    assert_eq!(
        disabled["fidelity"]["disabled_languages"][0]["feature_gate"],
        "lang:solidity"
    );
}

#[test]
fn scan_files_shortcuts_boundary_edges_and_features_lang() {
    let mut repo = rust_repo("app");
    repo.write("src/lib.rs", "pub mod core;\npub mod api;\n")
        .write(
            "src/core/mod.rs",
            "pub fn work() -> i32 { 7 }\n#[test] fn t_work() {}\n",
        )
        .write(
            "src/api/mod.rs",
            "use crate::core::work;\npub fn serve() -> i32 { work() }\n",
        )
        .write("src/skip.rs", "pub fn skip() {}\n")
        .with_kcl_mod("app", &[])
        .spec(
            "system.k",
            &spec_kcl(
                r#"
ael.Component("core") { title = "Core", statement = "Core." }
ael.Component("api") { title = "API", statement = "API.", uses = [ref.component("core")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**"), impl.file("src/lib.rs")] }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**")] }
"#,
            ),
        );
    let manifest = std::fs::read_to_string(repo.root().join(".ael/kcl.mod")).unwrap();
    repo.spec(
        "kcl.mod",
        &format!("{manifest}\n[ael]\nignore = [\"src/skip.rs\"]\n"),
    );
    repo.commit("init");

    let files = run_json(
        repo.root(),
        &["scan", "--section", "files", "--json"],
        false,
    );
    assert_eq!(files["files"]["total"], 3);
    assert!(
        files["files"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["file"] != "src/skip.rs")
    );

    // `--symbols` and `--tests` shortcuts skip Git and match explicit `--section`.
    for section in ["symbols", "tests"] {
        let short = run_json(
            repo.root(),
            &["scan", &format!("--{section}"), "--json"],
            false,
        );
        let explicit = run_json(
            repo.root(),
            &["scan", "--section", section, "--json"],
            false,
        );
        assert_eq!(short, explicit);
        assert_eq!(short["git"]["commits_scanned"], 0);
    }

    // `--include-boundary-edges` surfaces cross-boundary edges and matches UDS daemon.
    let without = run_json(
        repo.root(),
        &["scan", "--path", "src/core", "--json"],
        false,
    );
    assert_eq!(without["one_way_edges"]["total"], 0);
    let with_edges = assert_daemon_parity(
        repo.root(),
        &[
            "scan",
            "--path",
            "src/core",
            "--include-boundary-edges",
            "--json",
        ],
    );
    assert!(with_edges["one_way_edges"]["total"].as_u64().unwrap() >= 1);

    // `features --lang` returns capabilities and rejects unknown languages with exit 2.
    let feat = run_json(
        repo.root(),
        &["features", "--lang", "rust", "--json"],
        false,
    );
    assert_eq!(feat[0]["id"], "lang:rust");
    assert_eq!(
        feat[0]["capabilities"]["import_precision"],
        "symbol_reexport"
    );
    assert_eq!(
        run(repo.root(), &["features", "--lang", "bogus"], false)
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn one_call_returns_all_files_symbols_and_importers() {
    let repo = TestRepo::non_git();
    repo.write("src/base.ts", "export function shared() {}\n");
    for i in 0..24 {
        repo.write(
            &format!("src/client{i}.ts"),
            &format!(
                "import {{ shared }} from './base';\nexport function client{i}() {{ shared(); }}\n"
            ),
        );
    }
    for (flags, key, count) in [
        (vec!["--section", "files"], "files", 25),
        (vec!["--symbols"], "symbols", 25),
        (vec!["--anchors", "--path", "src"], "declarations", 25),
        (
            vec!["--refs", "src/base.ts#shared"],
            "incoming_production",
            24,
        ),
    ] {
        let mut args = vec!["scan"];
        args.extend(flags);
        args.push("--json");
        let report = run_json(repo.root(), &args, false);
        assert_eq!(
            report[key]["items"].as_array().unwrap().len(),
            count,
            "{key}"
        );
    }
}
