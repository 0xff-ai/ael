use ael_engine::{
    AnchorScanOptions, AnchorTargetStatus, Engine, EngineConfig, RefPrecision, RefRouteKind,
    RefTargetKind, RefsDirection, RefsScanOptions, ScanOptions, render_refs_markdown,
};
use ael_testkit::TestRepo;

fn rust_repo(name: &str) -> TestRepo {
    let repo = TestRepo::new();
    repo.write(
        "Cargo.toml",
        &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
    );
    repo
}

#[test]
fn scan_files_section_and_planning_skip_git_when_not_needed() {
    let repo = rust_repo("planner");
    repo.write("src/lib.rs", "pub mod core;\npub fn entry() {}\n")
        .write("src/core.rs", "pub fn work() {}\n")
        .write("tests/check.rs", "#[test]\nfn works() {}\n");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    let files = engine
        .scan_report(&ScanOptions {
            section: Some("files".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(!files.uses_history());
    assert_eq!(files.git.commits_scanned, 0);
    let rows = files.files.as_ref().expect("files section");
    assert_eq!(rows.total, 2);
    let paths: Vec<_> = rows.items.iter().map(|row| row.file.as_str()).collect();
    assert_eq_paths(&paths, &["src/core.rs", "src/lib.rs"]);
    assert!(
        rows.items
            .iter()
            .any(|row| row.file == "src/lib.rs" && row.role == "production")
    );

    for section in ["symbols", "tests", "fidelity", "units"] {
        let report = engine
            .scan_report(&ScanOptions {
                section: Some(section.into()),
                ..Default::default()
            })
            .unwrap();
        assert!(!report.uses_history(), "{section}");
        assert_eq!(report.git.commits_scanned, 0, "{section}");
    }
}

fn assert_eq_paths(actual: &[&str], expected: &[&str]) {
    let mut actual = actual.to_vec();
    actual.sort_unstable();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

#[test]
fn scan_returns_complete_results_without_pagination() {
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
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let files = engine
        .scan_report(&ScanOptions {
            section: Some("files".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(files.files.unwrap().items.len(), 25);
    let symbols = engine
        .scan_report(&ScanOptions {
            symbols: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(symbols.symbols.unwrap().items.len(), 25);
    let anchors = engine
        .scan_anchors_report(&AnchorScanOptions {
            path: Some("src".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(anchors.declarations.items.len(), 25);
    let refs = engine
        .scan_refs_report(&RefsScanOptions {
            target: "src/base.ts#shared".into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    assert_eq!(refs.incoming_production.items.len(), 24);
}

#[test]
fn anchors_report_ranks_callables_handles_visibility_aliases_and_batch_targets() {
    let ts = TestRepo::non_git();
    ts.write("package.json", "{ \"name\": \"order\" }\n");
    let mut src = String::from("export class Client {\n");
    for i in 1..=25 {
        src.push_str(&format!("  private field_{i:02}: number = {i};\n"));
    }
    src.push_str(
        "  public request(): number { return 1; }\n  public fetch(): number { return 2; }\n}\n",
    );
    ts.write("src/client.ts", &src);
    let mut ts_engine = Engine::new(EngineConfig::new(ts.root())).unwrap();
    let ordered = ts_engine
        .scan_anchors_report(&AnchorScanOptions {
            path: Some("src/client.ts".into()),
            ..Default::default()
        })
        .unwrap();
    let names: Vec<_> = ordered
        .declarations
        .items
        .iter()
        .map(|row| row.name.as_str())
        .collect();
    assert!(names[..2].contains(&"request") && names[..2].contains(&"fetch"));

    let repo = rust_repo("anchors");
    repo.write(
        "src/lib.rs",
        "pub fn recall() {}\npub struct Client;\nimpl Client { pub fn call(&self) {} }\npub fn call() {}\npub fn run() {}\npub(crate) fn hidden() {}\nfn private() {}\npub fn add_routes() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn inline_ok() { super::run(); }\n}\n",
    )
    .write("src/alt.rs", "pub fn run() {}\npub fn add_route() {}\n")
    .write("src/jobs.ts", "export class Job { start() {} }\n")
    .write("src/hono.ts", "export class Hono { #dispatch() {} }\n")
    .write("jobs/store.go", "package storage\nfunc Open() {}\n")
    .write("notes.txt", "doc\n")
    .write("tests/suite.rs", "use anchors::run;\npub fn setup() {}\n#[test]\nfn external() { run(); }\n");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    let scoped = engine
        .scan_anchors_report(&AnchorScanOptions {
            path: Some("src/lib.rs".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(
        scoped
            .declarations
            .items
            .iter()
            .all(|row| row.file == "src/lib.rs")
    );
    assert!(scoped.non_ast_recipes.is_empty());
    assert_eq!(scoped.hidden_internal_declarations, 2);
    assert!(
        scoped
            .declarations
            .items
            .iter()
            .any(|r| r.name == "inline_ok" && r.is_test_entry)
    );
    assert!(
        scoped
            .declarations
            .items
            .iter()
            .all(|r| r.is_test_entry || r.visibility == "pub")
    );

    let suite = engine
        .scan_anchors_report(&AnchorScanOptions {
            path: Some("tests/suite.rs".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(suite.hidden_internal_declarations, 1);
    assert_eq!(suite.declarations.total, 1);
    assert_eq!(suite.declarations.items[0].name, "external");

    let browse = engine
        .scan_anchors_report(&AnchorScanOptions {
            match_name: Some("call".into()),
            ..Default::default()
        })
        .unwrap();
    let browse_names: Vec<_> = browse
        .declarations
        .items
        .iter()
        .map(|row| row.qualified.as_str())
        .collect();
    assert_eq!(browse_names, ["call", "Client::call", "recall"]);

    let hidden = engine
        .scan_anchors_report(&AnchorScanOptions {
            path: Some("src/lib.rs".into()),
            match_name: Some("hidden".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(hidden.declarations.total, 0);
    assert_eq!(hidden.hidden_internal_declarations, 1);

    for (name, visibility) in [("hidden", "internal"), ("private", "private")] {
        let filtered = engine
            .scan_anchors_report(&AnchorScanOptions {
                match_name: Some(name.into()),
                exact: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(filtered.hidden_internal_declarations, 1);
        assert!(filtered.declarations.items.is_empty());
        let exact = engine
            .scan_anchors_report(&AnchorScanOptions {
                match_name: Some(name.into()),
                internal: true,
                exact: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(exact.declarations.total, 1);
        assert_eq!(exact.declarations.items[0].visibility, visibility);
    }
    for (alias, qualified) in [("Job.start", "Job::start"), ("storage::Open", "Open")] {
        let exact = engine
            .scan_anchors_report(&AnchorScanOptions {
                match_name: Some(alias.into()),
                exact: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(exact.declarations.items[0].qualified, qualified);
    }

    let scoped_miss = engine
        .scan_anchors_report(&AnchorScanOptions {
            path: Some("src/lib.rs".into()),
            match_name: Some("add_route".into()),
            exact: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(scoped_miss.declarations.total, 0);

    let filtered = engine
        .scan_anchors_report(&AnchorScanOptions {
            targets: vec![
                "src/lib.rs#hidden".into(),
                "private".into(),
                "src/lib.rs".into(),
            ],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(filtered.hidden_internal_declarations, 4);
    for target in &filtered.targets[..2] {
        assert_eq!(target.status, AnchorTargetStatus::Hidden);
        assert!(
            target
                .error
                .as_deref()
                .is_some_and(|hint| hint.contains("--internal"))
        );
    }
    assert!(
        filtered.targets[..2]
            .iter()
            .all(|r| r.declarations.is_empty())
    );
    assert!(
        filtered.targets[2]
            .declarations
            .iter()
            .any(|r| r.is_test_entry)
    );
    assert!(filtered.render_compact().contains("--internal"));

    let batch = engine
        .scan_anchors_report(&AnchorScanOptions {
            internal: true,
            targets: vec![
                "src/lib.rs#hidden".into(),
                "run".into(),
                "src/lib.rs#add_route".into(),
                "../bad.rs#run".into(),
                "notes.txt".into(),
                "src/lib.rs#inline_ok".into(),
                "#dispatch".into(),
                "src/hono.ts#Hono::#dispatch".into(),
                "Hono.#dispatch".into(),
                "missing".into(),
            ],
            ..Default::default()
        })
        .unwrap();
    assert!(batch.targets[0].declarations[0].recipe.is_some());
    let statuses: Vec<_> = batch.targets.iter().map(|row| row.status).collect();
    assert_eq!(
        statuses,
        [
            AnchorTargetStatus::Resolved,
            AnchorTargetStatus::Ambiguous,
            AnchorTargetStatus::NotFound,
            AnchorTargetStatus::InvalidTarget,
            AnchorTargetStatus::Resolved,
            AnchorTargetStatus::Resolved,
            AnchorTargetStatus::Resolved,
            AnchorTargetStatus::Resolved,
            AnchorTargetStatus::Resolved,
            AnchorTargetStatus::NotFound,
        ]
    );
    assert_eq!(
        batch.targets[4].file_recipe.as_deref(),
        Some("impl.file(\"notes.txt\")")
    );
    assert_eq!(
        batch.targets[5].declarations[0].recipe.as_deref(),
        Some("impl.symbol(\"inline_ok\")")
    );
    for target in &batch.targets[6..=8] {
        assert_eq!(target.declarations[0].qualified, "Hono::#dispatch");
    }
}

#[test]
fn refs_report_handles_rust_ts_go_c_cuda_directions_honesty_and_ambiguity() {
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
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine
        .scan_refs_report(&RefsScanOptions {
            target: "src/config/inner.rs#reload".into(),
            direction: RefsDirection::Both,
        })
        .unwrap();
    assert_eq!(report.target.kind, RefTargetKind::Symbol);
    assert_eq!(
        report.target.import_precision,
        Some(ael_model::ImportPrecisionKind::SymbolReexport)
    );
    let admin = report
        .incoming_production
        .items
        .iter()
        .find(|row| row.file == "src/admin.rs")
        .expect("admin importer");
    assert_eq!(admin.local_alias.as_deref(), Some("reload_cfg"));
    assert_eq!(admin.route_kind, RefRouteKind::Reexport);
    assert_eq!(
        admin.first_hop.as_ref().map(|hop| hop.file.as_str()),
        Some("src/config/mod.rs")
    );
    assert!(
        report
            .incoming_tests
            .items
            .iter()
            .any(|row| row.file == "tests/it_reload.rs")
    );
    assert!(
        report
            .incoming_tests
            .items
            .iter()
            .any(|row| row.file == "src/admin.rs" && row.is_test)
    );
    assert!(
        report
            .incoming_tests
            .items
            .iter()
            .all(|row| row.file != "src/config/inner.rs")
    );

    let out = engine
        .scan_refs_report(&RefsScanOptions {
            target: "src/admin.rs#handle".into(),
            direction: RefsDirection::Out,
        })
        .unwrap();
    assert!(
        out.outgoing
            .items
            .iter()
            .any(|row| row.file == "src/config/inner.rs" && row.file_scoped)
    );
    let in_file = engine
        .scan_refs_report(&RefsScanOptions {
            target: "src/admin.rs".into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    let both_file = engine
        .scan_refs_report(&RefsScanOptions {
            target: "src/admin.rs".into(),
            direction: RefsDirection::Both,
        })
        .unwrap();
    assert_eq!(
        both_file.honesty.resolution_counts,
        in_file.honesty.resolution_counts
    );

    // TypeScript barrels, enclosing types, file leads, and ambiguity/missing errors.
    let ts = TestRepo::non_git();
    ts.write("package.json", "{\"name\":\"web\"}\n")
        .write(
            "src/host.ts",
            "export interface Host { id: string }\nexport class Hono { request() {} }\nexport function request() {}\n",
        )
        .write("src/index.ts", "export { type Host } from './host';\n")
        .write(
            "src/consumer.ts",
            "import type { Host } from './index';\nexport type H = Host;\n",
        )
        .write(
            "src/app.ts",
            "import { Hono } from './host';\nnew Hono().request();\n",
        )
        .write(
            "src/other.ts",
            "import { request } from './host';\nrequest();\n",
        )
        .write(
            "src/ns.ts",
            "import * as api from './host';\nnew api.Hono().request();\n",
        )
        .write("src/dup_a.ts", "export function collide() { return 1; }\n")
        .write("src/dup_b.ts", "export function collide() { return 2; }\n");
    let mut ts_engine = Engine::new(EngineConfig::new(ts.root())).unwrap();
    let host = ts_engine
        .scan_refs_report(&RefsScanOptions {
            target: "src/host.ts#Host".into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    assert!(
        host.incoming_production
            .items
            .iter()
            .any(|row| row.file == "src/consumer.ts" && row.type_only == Some(true))
    );
    let method = ts_engine
        .scan_refs_report(&RefsScanOptions {
            target: "Hono::request".into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    assert!(
        method
            .incoming_production
            .items
            .iter()
            .any(|row| row.file == "src/app.ts" && row.precision == RefPrecision::EnclosingType)
    );
    assert!(
        method
            .incoming_production
            .items
            .iter()
            .any(|row| row.file == "src/ns.ts" && row.precision == RefPrecision::FileFallback)
    );
    assert!(
        method
            .file_leads
            .items
            .iter()
            .any(|row| row.file == "src/other.ts")
    );
    let amb = ts_engine
        .scan_refs_report(&RefsScanOptions {
            target: "collide".into(),
            direction: RefsDirection::In,
        })
        .unwrap_err()
        .to_string();
    assert!(amb.contains("src/dup_a.ts#collide") && amb.contains("src/dup_b.ts#collide"));
    assert!(
        ts_engine
            .scan_refs_report(&RefsScanOptions {
                target: "missing".into(),
                direction: RefsDirection::In,
            })
            .is_err()
    );

    // Go honesty limits.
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
    let mut go_engine = Engine::new(EngineConfig::new(go.root())).unwrap();
    let go_rep = go_engine
        .scan_refs_report(&RefsScanOptions {
            target: "pkg/store/client.go#Client::Get".into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    assert_eq!(go_rep.incoming_production.total, 0);
    assert!(
        go_rep
            .honesty
            .known_limits
            .iter()
            .any(|limit| limit.contains("same-package"))
    );

    // C direct vs transitive includes + snake_case Markdown tags.
    let c = TestRepo::non_git();
    c.write("src/leaf.h", "int leaf_fn(void);\n")
        .write("src/mid.h", "#include \"leaf.h\"\n")
        .write(
            "src/main.c",
            "#include \"mid.h\"\nint main(void) { return leaf_fn(); }\n",
        );
    let mut c_engine = Engine::new(EngineConfig::new(c.root())).unwrap();
    let direct = c_engine
        .scan_refs_report(&RefsScanOptions {
            target: "src/mid.h".into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    assert_eq!(
        direct.incoming_production.items[0].precision,
        RefPrecision::DirectInclude
    );
    assert!(render_refs_markdown(&direct).contains("[direct_include]"));
    let transitive = c_engine
        .scan_refs_report(&RefsScanOptions {
            target: "src/leaf.h".into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    assert_eq!(
        transitive.incoming_production.items[0].precision,
        RefPrecision::TransitiveInclude
    );
    assert!(render_refs_markdown(&transitive).contains("transitive_include"));

    // CUDA unsupported language honesty.
    let cuda = TestRepo::non_git();
    cuda.with_kcl_mod("gpu", &[]);
    let manifest = std::fs::read_to_string(cuda.path(".ael/kcl.mod")).unwrap();
    cuda.spec(
        "kcl.mod",
        &format!("{manifest}\n[ael]\nexperimental = [\"lang:cuda\"]\n"),
    );
    cuda.write("kernels/vec.cu", "__global__ void add_vec() {}\n");
    let mut cuda_engine = Engine::new(EngineConfig::new(cuda.root())).unwrap();
    let cuda_rep = cuda_engine
        .scan_refs_report(&RefsScanOptions {
            target: "kernels/vec.cu#add_vec".into(),
            direction: RefsDirection::In,
        })
        .unwrap();
    assert!(cuda_rep.honesty.unsupported_language);
}

#[test]
fn rust_trait_members_inherit_visibility() {
    let repo = rust_repo("traits");
    repo.write(
        "src/lib.rs",
        "
pub trait Api { fn required(); fn provided() {} const LIMIT: usize; type Item; }
trait Local { fn required(); }
pub(crate) trait Shared { fn required(); }
mod sealed { pub mod nested { pub trait Sealed { fn seal(); type Token; const ID: u8; } } }
pub(crate) mod inner { pub trait Internal { fn call(); } }
struct Impl;
impl Impl { fn helper() {} }
",
    );
    let report = Engine::new(EngineConfig::new(repo.root()))
        .unwrap()
        .scan_anchors_report(&AnchorScanOptions {
            internal: true,
            ..Default::default()
        })
        .unwrap();
    for (name, visibility) in [
        ("Api::required", "pub"),
        ("Api::provided", "pub"),
        ("Api::LIMIT", "pub"),
        ("Api::Item", "pub"),
        ("Local::required", "private"),
        ("Shared::required", "internal"),
        ("Sealed", "private"),
        ("Sealed::seal", "private"),
        ("Sealed::Token", "private"),
        ("Sealed::ID", "private"),
        ("Internal", "internal"),
        ("Internal::call", "internal"),
        ("Impl::helper", "private"),
    ] {
        let row = report
            .declarations
            .items
            .iter()
            .find(|r| r.qualified == name)
            .unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(row.visibility, visibility, "{name}");
    }
}

#[test]
fn anchor_scan_offers_binary_main_and_file_only_facades() {
    let repo = rust_repo("entry");
    repo.write("src/main.rs", "fn main() {} fn helper() {}")
        .write("src/lib.rs", "pub use external::Service;")
        .write("src/index.ts", "export { Api } from './api';")
        .write("src/default.ts", "export default function() {}")
        .write("src/bin/tool.rs", "pub fn api() {} fn main() {}");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let files = ["src/lib.rs", "src/index.ts", "src/default.ts"];
    let report = engine
        .scan_anchors_report(&AnchorScanOptions {
            targets: ["src/main.rs#main", "src/bin/tool.rs#main"]
                .into_iter()
                .chain(files)
                .map(str::to_owned)
                .collect(),
            ..Default::default()
        })
        .unwrap();
    let main = &report.targets[0].declarations[0];
    assert_eq!(main.visibility, "entry point");
    assert!(main.recipe.is_some());
    assert_eq!(report.targets[1].status, AnchorTargetStatus::Hidden);
    for (file, target) in files.into_iter().zip(&report.targets[2..]) {
        let recipe = format!("impl.file({file:?})");
        assert_eq!(target.file_recipe.as_ref(), Some(&recipe));
        let scoped = engine
            .scan_anchors_report(&AnchorScanOptions {
                path: Some(file.to_owned()),
                ..Default::default()
            })
            .unwrap();
        let text = ael_engine::render_anchor_scan_markdown(&scoped);
        assert!(
            text.contains(&recipe) && text.contains("no bindable declarations"),
            "{text}"
        );
    }
}
