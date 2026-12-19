use crate::{
    accepted_opts, assert_diag, assert_no_rule, open_engine, snapshot_diffs, snapshots, strict_opts,
};
use BreakingChange::ConfigChanged;
use DiffTarget::{Revision, Worktree};
use EngineError::{Compile, InvalidInput};
use ael_engine::*;
use ael_model::{Rule::*, Severity::Warning, views::FileKind};
use ael_testkit::{TestRepo, kcl};
use itertools::Itertools;
use rstest::rstest;
use serde_json::json;
use std::fs;

pub(super) fn commit(r: &mut TestRepo) -> GitRev {
    GitRev::parse(r.commit("snapshot")).unwrap()
}
pub(super) fn contracts<const N: usize>(
    e: &mut Engine,
    files: [&str; N],
) -> [Box<EditContract>; N] {
    let items = e.edit_contracts(&files.map(Into::into)).unwrap().items;
    let batch: [EditContractItem; N] = items.try_into().unwrap();
    batch.map(|item| match item {
        EditContractItem::Ok { contract, .. } => contract,
        err => panic!("{err:?}"),
    })
}
pub(super) fn configure(r: &TestRepo, s: &str) {
    r.with_kcl_mod("repo", &[]);
    let text = fs::read_to_string(r.path(".ael/kcl.mod")).unwrap();
    r.spec("kcl.mod", &format!("{text}\n[ael]\n{s}\n"));
}
fn roots(r: &TestRepo, s: &str) {
    configure(r, &format!("[ael.source_roots]\n{s}"))
}
fn minimal() -> TestRepo {
    let r = TestRepo::new();
    crate::write_minimal_workspace(&r);
    r
}
pub(super) fn boundary(caller: &str, binding: &str, extra: &str) -> TestRepo {
    let r = TestRepo::new();
    let spec = format!(
        r#"ael.Component("caller") {{ title="Caller", statement="Use public APIs.", forbids=[ref.component("secret")] }}
ael.Component("secret") {{ title="Secret", statement="Private API." }}
impl.Bind(ref.component("caller")) {{ owns=[impl.glob("{caller}")] }}
impl.Bind(ref.component("secret")) {{ {binding} }}
{extra}"#
    );
    r.with_kcl_mod("repo", &[]).spec("system.k", &kcl(&spec));
    r
}
fn app() -> TestRepo {
    let r = boundary("app/**", "owns=[impl.glob('private/**')]", "");
    r.write("app/main.py", "import shared\n");
    r.write("private/marker.py", "");
    r
}
const JAVA: &str = "experimental=['lang:java']";
const ROOTS: &str = "[ael.source_roots]\nunknown=[]\nrust=['lib']\npython=['','/etc','../outside','src/*','private','./private/']";
#[rstest]
#[case::gate("experimental=['lang:unknown','lang:rust']",1,"lang:unknown",&["unknown","rust"])]
#[case::java(JAVA,0,"",&["java"])]
#[case::assets("track_assets=['[bad','*.sql','{bad']",2,"",&[])]
#[case::roots(ROOTS,7,"base",&[])]
fn config_history(#[case] s: &str, #[case] n: usize, #[case] msg: &str, #[case] gates: &[&str]) {
    let mut r = app();
    r.write("private/shared.py", "");
    r.write("src/App.java", "class App {}");
    configure(&r, s);
    let b = commit(&mut r);
    let mut e = open_engine(&r);
    if n > 0 {
        assert!(matches!(e.check(&accepted_opts()), Err(InvalidInput(_))));
    }
    roots(&r, "python=['private']");
    let head = commit(&mut r);
    for d in snapshot_diffs(&mut e, &b, head.clone()) {
        let ds = &d.drift_findings;
        let warnings = ds.iter().filter(|w| w.rule == SpecSchema).collect_vec();
        assert_eq!(warnings.len(), n);
        for w in warnings {
            assert_eq!(w.severity, Warning);
            assert!(w.message.contains(msg));
        }
        if s == ROOTS {
            assert_no_rule(ds, ArchForbiddenDep, "valid root");
        }
        let edits = d.diff.breaking_changes;
        for gate in gates {
            let field = "kcl.mod [ael].experimental".into();
            let detail = format!("removed experimental gate `lang:{gate}`");
            assert!(edits.contains(&ConfigChanged { field, detail }));
        }
    }
    if s == JAVA {
        configure(&r, &format!("{JAVA}\n[ael.source_roots]\njava=['src']"));
        use ael_ast::SourceRootError::UnsupportedResolver;
        let error = UnsupportedResolver {
            resolver: "java".into(),
        };
        assert!(matches!(e.diff(&b,&Worktree),Err(InvalidInput(s)) if s==error.to_string()));
    } else {
        configure(&r, s);
        for t in snapshots(b) {
            let err = e.diff(&head, &t);
            let needle = if gates.is_empty() { "" } else { "unknown" };
            assert!(matches!(err,Err(InvalidInput(s)) if s.contains(needle)));
        }
    }
}
#[rstest]
#[case::unknown("unknown=[]")]
#[case::disabled("rust=['lib']")]
#[case::empty("python=['']")]
#[case::absolute("python=['/etc']")]
#[case::parent("python=['../outside']")]
#[case::glob("python=['src/*']")]
#[case::duplicate("python=['src','./src/']")]
fn invalid_head_roots(#[case] setting: &str) {
    let r = app();
    roots(&r, setting);
    let result = open_engine(&r).check(&Default::default());
    assert!(matches!(result, Err(InvalidInput(_))));
}

#[test]
fn config_discovery() {
    let r = TestRepo::new();
    configure(&r, "experimental=['not-a-gate']");
    assert!(scan_summary(r.root()).is_err());
    assert!(matches!(workspace_features(r.root()), Err(InvalidInput(_))));
    fixture!(r,
        "app/main.py" => "from pkg.rules import run\nrun()",
        "lib/pkg/rules.py" => "def run(): pass",
    );
    roots(&r, "python=['lib']");
    let mut e = open_engine(&r);
    let opts = ScanOptions {
        symbols: true,
        ..Default::default()
    };
    let rows = e.scan_report(&opts).unwrap().symbols.unwrap().items;
    let mut symbols = rows.iter();
    let run = symbols.find(|s| s.file == "lib/pkg/rules.py" && s.symbol == "run");
    assert_eq!(run.unwrap().importer_count, 1);
    roots(&r, "python=['../lib']");
    assert!(matches!(e.scan_report(&opts), Err(InvalidInput(_))));
    assert!(matches!(e.vet(&Default::default()), Err(InvalidInput(_))));
    configure(&r, "experimental=['lang:solidity']");
    r.spec("bad.k", "import ael\nael.Component(");
    let mut features = workspace_features(r.root()).unwrap().into_iter();
    assert!(features.any(|f| f.id == "lang:solidity" && f.enabled));
}
#[test]
fn config_live_cache() {
    let mut r = minimal();
    let b = commit(&mut r);
    let mut e = open_engine(&r);
    e.diff(&b, &Worktree).unwrap();
    let entries = e.cached_git_entries();
    let roots = "[ael.source_roots]\npython";
    let first = format!("{roots}=['src','lib']");
    let next = format!("{roots}=['lib','src']");
    for extra in ["", &first, &next] {
        configure(&r, &format!("track_assets=['assets/**']\n{extra}"));
        assert!(e.refresh_if_stale().unwrap().source_reloaded);
        assert!(!e.refresh_if_stale().unwrap().source_reloaded);
        e.diff(&b, &Worktree).unwrap();
        assert_eq!(e.cached_git_entries(), entries);
    }
    let base = commit(&mut r);
    configure(&r, &first);
    let edits = e.diff(&base, &Worktree).unwrap().diff.breaking_changes;
    let help = ael_model::diff::render_change_rules_help();
    for name in ["[ael.source_roots]", "[ael].track_assets"] {
        let changed =
            |c: &BreakingChange| matches!(c,ConfigChanged{field,..} if field.contains(name));
        assert!(edits.iter().any(changed));
        assert!(help.contains(name));
    }
}

#[test]
fn config_compile_and_ignore() {
    let mut r = minimal();
    configure(&r, "experimental=['lang:unknown']");
    r.spec("system.k", "import ael\nael.Component(");
    let bad = commit(&mut r);
    crate::write_minimal_workspace(&r);
    let mut e = open_engine(&r);
    assert!(matches!(e.diff(&bad, &Worktree), Err(Compile(_))));
    configure(&r, "ignore=['src/**']");
    let base = commit(&mut r);
    r.with_kcl_mod("repo", &[]);
    r.write("src/lib.rs", "pub fn alpha()->bool {true}");
    for t in snapshots(commit(&mut r)) {
        let ds = e.diff(&base, &t).unwrap().drift_findings;
        assert_diag(&ds, DriftSignatureChanged, None, "", "ignore");
    }
}
#[test]
fn config_provider_and_manifests() {
    let caller = "caller.ts";
    let provider = "code=[impl.symbol('save',file='store.ts')]";
    let mut r = boundary(caller, provider, "");
    fixture!(r, caller => "import './store';", "store.ts" => "export function read() {}");
    let base = commit(&mut r);
    r.write("store.ts", "export function save() {}");
    let paths = ["Cargo.toml", "sub/Cargo.toml"];
    r.write(paths[0], "[package").write(paths[1], "name = [");
    r.write("sub/src/lib.rs", "pub fn sub() {}");
    let mut e = open_engine(&r);
    let head = commit(&mut r);
    let c = e.check(&accepted_opts()).unwrap();
    let ds = c.diagnostics();
    assert_diag(ds, ArchForbiddenDep, None, caller, "check");
    for path in paths {
        let name = format!("`{path}`");
        assert_diag(ds, IndexManifestRejected, Some(Warning), &name, "check");
    }
    for t in snapshots(head) {
        let ds = e.diff(&base, &t).unwrap().drift_findings;
        assert_diag(&ds, ArchForbiddenDep, None, caller, "diff");
        let rejected = ds.iter().filter(|d| d.rule == IndexManifestRejected);
        let warnings = rejected.filter(|d| d.severity == Warning && d.message.contains(paths[0]));
        let files = warnings.map(|d| d.loc.as_ref().unwrap().file.to_str().unwrap());
        assert!(files.eq(paths));
    }
}
#[cfg(unix)]
#[test]
fn asset_scope() {
    let mut r = minimal();
    configure(&r, "track_assets=['**/*.sql']");
    let base = commit(&mut r);
    let file = "db/schema.sql";
    fixture!(r, "vendor/schema.sql" => "select 1;", file => "select 2;");
    std::os::unix::fs::symlink("schema.sql", r.path("db/alias.sql")).unwrap();
    r.git(&["add", "db", "vendor"]);
    r.git(&["commit", "-m", "assets"]);
    let mut e = open_engine(&r);
    for t in snapshots(GitRev::head()) {
        let ds = e.diff(&base, &t).unwrap().drift_findings;
        let hits = ds.iter().filter(|d| d.rule == BindUnownedFile);
        let hit = hits.exactly_one().unwrap();
        assert_eq!(hit.loc.as_ref().unwrap().file.to_str(), Some(file));
    }
}
#[test]
fn gate_ownership() {
    let mut r = minimal();
    let kernel = "kernels/add.cu";
    fixture!(r,
        kernel => "__global__ void add() {}",
        "tests/add.cuh" => "__device__ void helper() {}",
        "tests/empty.cu" => "// empty",
        "Game.cs" => "class Game {}",
        "game.gd" => "class_name Game\n",
        "game.luau" => "return {}",
        "module.lua" => "return {}",
    );
    let mut e = open_engine(&r);
    for (gate, expected) in [
        ("", &[][..]),
        ("csharp", &["Game.cs"]),
        ("gdscript", &["game.gd"]),
        ("luau", &["game.luau", "module.lua"]),
        ("cuda", &["add.cu"]),
    ] {
        if !gate.is_empty() {
            configure(&r, &format!("experimental=['lang:{gate}']"));
        }
        r.commit("gate");
        let c = e.check(&strict_opts()).unwrap();
        let unowned = c.diagnostics().iter().filter(|d| d.rule == BindUnownedFile);
        let files = unowned.map(|d| d.loc.as_ref().unwrap().file.file_name().unwrap());
        assert_eq!(files.sorted().collect_vec(), expected);
        if gate.is_empty() {
            assert_eq!(e.vet(&Default::default()).unwrap().ignored_files, 0);
        }
    }
    let c = e.check(&strict_opts()).unwrap();
    assert_diag(c.diagnostics(), BindUnownedFile, None, kernel, "cuda");
    assert_eq!(e.vet(&Default::default()).unwrap().ignored_files, 2);
    r.remove("src/lib.rs");
    api(&r, "kernels/**", "add");
    assert_eq!(e.pin().unwrap().signatures, 1);
    r.commit("owned");
    let c = e.check(&strict_opts()).unwrap();
    assert_eq!(c.error_count(), 0);
    assert_no_rule(c.diagnostics(), BindUnownedFile, "owned");
    assert!(contracts(&mut e, ["kernels/next.cu"])[0].boundaries_enforced);
}
pub(super) fn operation(r: &TestRepo, owner: &str, code: &str) {
    let spec = format!(
        "ael.Operation(ref.component('{owner}'),'run') {{title='Run',statement='Run task.'}}\nimpl.Bind(ref.component('{owner}').operation('run')) {{code=[{code}]}}"
    );
    r.spec("op.k", &kcl(&spec));
}
fn api(r: &TestRepo, glob: &str, symbol: &str) {
    let body = format!(
        "ael.Component('api') {{title='API', statement='Service API.'}}\nimpl.Bind(ref.component('api')) {{owns=[impl.glob('{glob}')]}}"
    );
    r.spec("system.k", &kcl(&body));
    operation(r, "api", &format!("impl.symbol('{symbol}')"));
}
#[test]
fn java_gate() {
    let mut r = TestRepo::new();
    r.write("README", "project");
    let base = commit(&mut r);
    let file = "App.java";
    r.write(file, "class App {}");
    let langs = ael_langs::builtins()
        .bind_languages(&["java".to_owned()].into())
        .unwrap();
    let config = ael_langs::builtins()
        .config_from_ignore_patterns(&[])
        .with_languages(langs);
    let graph = Default::default();
    use CodeDriftComparer as Drift;
    let root = r.root();
    let ds = Drift::check_drift(root, &graph, &[], &base, &Worktree).unwrap();
    assert_no_rule(&ds, BindUnownedFile, "stable");
    let ds = Drift::check_drift_with_config(root, &graph, &config, &base, &Worktree).unwrap();
    assert_diag(&ds, BindUnownedFile, None, file, "configured");
    r.remove(file);
    crate::write_minimal_workspace(&r);
    let java = "tests/Example.java";
    let rust = "tests/check.rs";
    fixture!(r, java => "class Example {}", rust => "fn check() {}");
    let mut e = open_engine(&r);
    for enabled in [false, true] {
        if enabled {
            configure(&r, JAVA);
        }
        let [example, neighbor] = contracts(&mut e, [java, rust]);
        assert_eq!(example.kind == FileKind::Test, enabled);
        assert_eq!(neighbor.tests.iter().any(|p| p == java), enabled);
    }
}
#[test]
fn java_gate_methods() {
    let mut r = TestRepo::new();
    configure(&r, JAVA);
    let mut e = open_engine(&r);
    let file = "web/src/main/java/Service.java";
    let src = "package app; public class Service { public int calculate() { return 1; } }";
    api(&r, "web/**", "app.Service.calculate");
    r.write(file, src);
    assert_eq!(e.pin().unwrap().signatures, 1);
    r.commit("pin");
    r.write(file, &src.replace("return 1", "return 2"));
    assert_eq!(e.check(&Default::default()).unwrap().error_count(), 0);
    let overload = "int calculate(int x) { return x; } public int calculate";
    for (method, rule) in [
        ("long calculate", DriftSignatureChanged),
        (overload, BindBrokenAnchor),
    ] {
        r.write(file, &src.replace("int calculate", method));
        let c = e.check(&Default::default()).unwrap();
        assert_diag(c.diagnostics(), rule, None, "", method);
    }
    r.remove(".ael/op.k");
    let prior = r#"{"scheme":2}"#;
    r.write(PINS_REL_PATH, prior);
    let paths = ["one/Service.java", "two/Service.java"];
    let src = "package p; public class Service { public void run() {} }";
    let symbols = paths.map(|file| {
        r.write(file, src);
        format!("impl.symbol('p.Service.run',file='{file}')")
    });
    let symbols = symbols.join(",");
    for field in ["code", "verified_by"] {
        let spec = format!(
            "ael.Component('api') {{title='API', statement='Service API.'}}\nimpl.Bind(ref.component('api')) {{owns=[impl.glob('**/*.java')], {field}=[{symbols}]}}"
        );
        r.spec("system.k", &kcl(&spec));
        for result in [e.pin(), e.migrate_pins()] {
            let err = result.unwrap_err().to_string();
            for s in ["component.api", "p::Service::run", paths[0], paths[1]] {
                assert!(err.contains(s));
            }
            assert_eq!(fs::read_to_string(r.path(PINS_REL_PATH)).unwrap(), prior);
        }
    }
}
#[rstest]
#[case::python("python", "app/main.py", "import shared", "shared.py")]
#[case::c("c", "app/main.c", "#include <shared.h>", "shared.h")]
fn root_edits(#[case] lang: &str, #[case] caller: &str, #[case] import: &str, #[case] file: &str) {
    let safe = r#"ael.Component("safe") {title="Safe", statement="Public API."}
impl.Bind(ref.component("safe")) {owns=[impl.glob("a/**")]}"#;
    let mut r = boundary("app/**", "owns=[impl.glob('b/**')]", safe);
    r.write(caller, import)
        .write(&format!("a/{file}"), "")
        .write(&format!("b/{file}"), "");
    let mut e = open_engine(&r);
    let mut base = commit(&mut r);
    let key = format!("kcl.mod [ael.source_roots].{lang}");
    for (list, action) in [
        ("'a','b'", "added"),
        ("'b','a'", "reordered"),
        ("'a'", "removed"),
    ] {
        roots(&r, &format!("{lang}=[{list}]"));
        let head = commit(&mut r);
        for d in snapshot_diffs(&mut e, &base, head.clone()) {
            let edits = d.diff.breaking_changes.iter().filter_map(|c| match c {
                ConfigChanged { field, detail } if field == &key => Some(detail),
                _ => None,
            });
            assert!(edits.exactly_one().unwrap().contains(action));
            let ds = d.drift_findings;
            let mut hits = ds.iter().filter(|d| d.rule == ArchForbiddenDep);
            let found = hits.any(|d| d.loc.as_ref().unwrap().file.ends_with(caller));
            assert_eq!(found, action == "reordered");
        }
        base = head;
    }
}
#[test]
fn root_presence() {
    let mut r = app();
    roots(&r, "python=['private/lib']");
    let base = commit(&mut r);
    let mut e = open_engine(&r);
    let mut check = |missing, forbidden| {
        assert!(e.refresh_if_stale().unwrap().source_reloaded);
        let c = e.check(&Default::default()).unwrap();
        let ds = c.diagnostics();
        let warnings = ds.iter().filter(|d| d.severity == Warning);
        let mut hints = warnings.filter(|d| d.rule == ConfigSourceRootMissing);
        let terms = ["private/lib", "directory"];
        let found = hints.any(|d| terms.iter().all(|s| d.message.contains(s)));
        assert_eq!(found, missing);
        assert_eq!(ds.iter().any(|d| d.rule == ArchForbiddenDep), forbidden);
        assert!(!e.refresh_if_stale().unwrap().source_reloaded);
    };
    check(true, false);
    fs::create_dir(r.path("private/lib")).unwrap();
    check(false, false);
    r.write("private/lib/shared.py", "");
    check(false, true);
    let head = Revision(commit(&mut r));
    fs::remove_dir_all(r.path("private/lib")).unwrap();
    check(true, false);
    r.write("shared.py", "");
    roots(&r, "python=['../invalid']");
    let ds = e.diff(&base, &head).unwrap().drift_findings;
    assert_diag(&ds, ArchForbiddenDep, None, "", "provider");
    assert_no_rule(&ds, ConfigSourceRootMissing, "snapshot");
}
#[test]
fn root_hints() {
    let caller = "src_root/pkg/core/rules.py";
    let models = "owns=[impl.glob('src_root/pkg/models/**')]";
    let r = boundary("src_root/pkg/core/**", models, "");
    operation(&r, "caller", &format!("impl.symbol('run',file='{caller}')"));
    fixture!(r,
        caller => "from pkg.models.order import Order\ndef run(): return Order()",
        "src_root/pkg/models/order.py" => "class Order: pass",
    );
    let mut e = open_engine(&r);
    let pin = |e: &mut Engine| {
        e.pin().unwrap();
        fs::read(r.path(PINS_REL_PATH)).unwrap()
    };
    let before = pin(&mut e);
    let c = e.check(&Default::default()).unwrap();
    assert_no_rule(c.diagnostics(), ArchForbiddenDep, "default");
    let mut hints = c.diagnostics().iter().filter(|d| d.severity == Warning);
    let hint = hints.find(|d| d.message.contains("src_root") && d.message.contains("source_roots"));
    assert_eq!(hint.unwrap().doc, "ael doc kcl.mod");
    roots(&r, "python=['src_root']");
    let c = e.check(&Default::default()).unwrap();
    let hit = c.diagnostics().iter().find(|d| d.rule == ArchForbiddenDep);
    let loc = hit.unwrap().loc.as_ref().unwrap();
    assert!(loc.file.ends_with(caller));
    assert_eq!(loc.line, 1);
    assert_eq!(before, pin(&mut e));
}
#[test]
fn root_shadow() {
    let r = boundary(
        "app/**",
        "owns=[impl.glob('local/**')]",
        r#"ael.Component("outside") {title="Outside",statement="External package.",external=True}
impl.Bind(ref.component("outside")) {packages=["pkg"]}
ael.Component("vendor.h") {title="Header",statement="External header.",external=True}"#,
    );
    fixture!(r,
        "app/main.py" => "import pkg",
        "local/pkg/__init__.py" => "value = 1",
        "app/main.c" => "#include <vendor.h>",
        "local/vendor.h" => "int f(void);",
    );
    let mut e = open_engine(&r);
    let c = e.check(&Default::default()).unwrap();
    assert_eq!(c.error_count(), 0);
    let ds = c.diagnostics();
    assert!(!ds.iter().any(|d| d.message.contains("source_roots")));
    roots(&r, "python=['local']\nc=['local']");
    let c = e.check(&Default::default()).unwrap();
    for name in ["outside", "vendor.h"] {
        let mut warnings = c.diagnostics().iter().filter(|d| d.severity == Warning);
        let terms = ["shadow", "`local`", name];
        assert!(warnings.any(|d| terms.iter().all(|s| d.message.contains(s))));
    }
}

#[test]
fn manifest_wire_order() {
    let repo = TestRepo::new();
    fixture!(
        repo,
        "Cargo.toml" => "[package]\nname='rust'\n[workspace]\nmembers=['crates/*']",
        "crates/lib/Cargo.toml" => "[package]\nname='lib'",
        "other/Cargo.toml" => "[package]\nname='other'",
        "package.json" => r#"{"name":"js","workspaces":{"packages":["packages/*"]},"exports":"./index.js"}"#,
        "pnpm-workspace.yaml" => "packages:\n  - 'apps/*'\n  - '!packages/private'\n",
        "apps/web/package.json" => r#"{"name":"web"}"#,
        "packages/private/package.json" => r#"{"name":"private"}"#,
        "packages/api/package.json" => r#"{"name":"api","exports":{"./z":"./z.js",".":"./main.js"}}"#,
        "go.mod" => "module example.com/root\n",
        "pyproject.toml" => "[tool.poetry]\nname='py'",
    );
    let expected = json!({"units":[
        {"kind":"go","root":".","name":"example.com/root"},
        {"kind":"npm","root":".","name":"js","exports":["./index.js"]},
        {"kind":"python","root":".","name":"py"},
        {"kind":"cargo","root":".","name":"rust"},
        {"kind":"npm","root":"apps/web","name":"web"},
        {"kind":"cargo","root":"crates/lib","name":"lib"},
        {"kind":"npm","root":"packages/api","name":"api","exports":[".","./z"]}
    ]});
    assert_eq!(
        serde_json::to_value(ManifestFacts::discover(repo.root())).unwrap(),
        expected
    );
}

#[test]
fn workspace_members_cannot_escape_the_repository() {
    let repo = TestRepo::new();
    repo.write("inside/Cargo.toml", "[workspace]\nmembers=['../outside']")
        .write("inside/package.json", r#"{"workspaces":["../outside"]}"#)
        .write("outside/Cargo.toml", "[package]\nname='outside'")
        .write("outside/package.json", r#"{"name":"outside"}"#);
    let facts = ManifestFacts::discover(&repo.root().join("inside"));
    assert_eq!(
        serde_json::to_value(facts.units).unwrap(),
        json!([
            {"kind":"cargo","root":".","name":"inside"},
            {"kind":"npm","root":".","name":"inside"}
        ])
    );
}

#[cfg(unix)]
#[test]
fn codeowners_skips_links() {
    let repo = TestRepo::new();
    repo.write("outside", "* @outside\n");
    let root = repo.root().join("inside");
    for path in [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"] {
        let link = root.join(path);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(repo.root().join("outside"), link).unwrap();
    }
    assert_eq!(ManifestFacts::discover(&root), ManifestFacts::default());
}
#[test]
fn unreadable_codeowners_blocks_fallback() {
    let repo = TestRepo::new();
    repo.write_bytes(".github/CODEOWNERS", b"\xff")
        .write("CODEOWNERS", "* @unexpected");
    assert!(ManifestFacts::discover(repo.root()).codeowners.is_empty());
}

#[test]
fn auto_ignores() {
    let repo = TestRepo::new();
    let files = "src/generated/gen/a.rs api.d.mts ui/vite.config.js tests/mock.d.ts src/main.ts myvite.config.ts";
    for file in files.split_whitespace() {
        repo.write(file, "");
    }
    let actual = collect_auto_ignores(repo.root(), &[" extra/** ".into()]).unwrap();
    let expected = "api.d.mts extra/** src/generated/** ui/vite.config.js";
    assert!(actual.iter().eq(expected.split_whitespace()), "{actual:?}");
}

#[test]
fn generated_java_requires_gate() {
    let repo = TestRepo::non_git();
    repo.write("pkg/generated/Main.java", "class Main {}");
    assert!(collect_auto_ignores(repo.root(), &[]).unwrap().is_empty());
    repo.spec("kcl.mod", "[ael]\nexperimental = ['lang:java']\n");
    assert_eq!(
        collect_auto_ignores(repo.root(), &[]).unwrap(),
        ["pkg/generated/**"]
    );
}
