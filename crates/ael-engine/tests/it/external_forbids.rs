use crate::{
    fixture_path,
    index_config::{boundary, commit, configure},
    open_engine,
};
use ael_engine::{CheckOptions, Engine, EngineConfig};
use ael_model::Rule;
use ael_testkit::{TestRepo, fixture_str, kcl};
use rstest::rstest;

fn repo_ignoring(path: &str) -> TestRepo {
    let repo = TestRepo::new();
    configure(&repo, &format!("ignore = [{path:?}]"));
    repo
}

#[derive(Clone, Copy)]
enum Binding<'a> {
    Local(&'a str),
    External(&'a [&'a str]),
}
use Binding::*;

fn forbidden_repo(ignore: Option<&str>, caller: &[&str], targets: &[(&str, Binding)]) -> TestRepo {
    use std::fmt::Write;
    let repo = match ignore {
        Some(path) => repo_ignoring(path),
        None => {
            let repo = TestRepo::new();
            repo.with_kcl_mod("repo", &[]);
            repo
        }
    };
    let ids: Vec<_> = targets.iter().map(|(id, _)| id).collect();
    let mut body = format!(
        r#"ael.Component("caller") {{ title="Caller", statement="Caller.", forbids=[ref.component(n) for n in {ids:?}] }}
impl.Bind(ref.component("caller")) {{ code = [impl.glob(g) for g in {caller:?}] }}
"#
    );
    for &(id, ref binding) in targets {
        let external = if matches!(binding, External(_)) {
            ", external=True"
        } else {
            ""
        };
        writeln!(
            body,
            r#"ael.Component("{id}") {{ title="Fixture", statement="Dependency."{external} }}"#
        )
        .unwrap();
        let value = match binding {
            Local(glob) => format!("code = [impl.glob({glob:?})]"),
            External([]) => continue,
            External(names) => format!(
                "code = [{}]",
                names
                    .iter()
                    .map(|name| format!("impl.package({name:?})"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        writeln!(body, "impl.Bind(ref.component({id:?})) {{ {value} }}").unwrap();
    }
    repo.spec("system.k", &kcl(&body));
    repo
}

fn assert_forbidden_imports(engine: &mut Engine, file: &str, expected: &[(u64, &str, &str)]) {
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        report
            .diagnostics()
            .iter()
            .all(|d| d.rule != Rule::BindUnboundFile),
        "{report:?}"
    );
    assert_eq!(report.error_count(), expected.len(), "{report:?}");
    let mut findings: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::ArchForbiddenDep)
        .collect();
    findings.sort_by_key(|diag| diag.loc.as_ref().unwrap().line);
    assert_eq!(findings.len(), expected.len(), "{report:?}");
    for (diag, &(line, target, route)) in findings.into_iter().zip(expected) {
        let loc = diag.loc.as_ref().unwrap();
        assert!(loc.file.ends_with(file), "{diag:?}");
        assert_eq!(loc.line, line, "{diag:?}");
        assert!(
            diag.message
                .contains(&format!("(component.{target}{route})")),
            "{diag:?}"
        );
    }
}
fn assert_drift(findings: &[ael_model::Diagnostic], file: &str, line: u64, message: &str) {
    assert_eq!(findings.len(), 1, "{findings:?}");
    let finding = &findings[0];
    assert_eq!(finding.rule, Rule::ArchForbiddenDep);
    assert!(finding.message.contains(message), "{finding:?}");
    let loc = finding.loc.as_ref().unwrap();
    assert_eq!(loc.file, std::path::Path::new(file), "{finding:?}");
    assert_eq!(loc.line, line);
}
#[test]
fn internal_forbid_can_skip_explicit_type_only_import_export_declarations() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture_path(
        "external_forbids/internal_forbid_can_skip_explicit_type_only_import_export_declarations",
    ));
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    assert_forbidden_imports(
        &mut engine,
        "app/main.ts",
        &[(2, "private", ""), (4, "private", "")],
    );
}

#[test]
fn internal_forbid_counts_type_only_imports_by_default() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture_path(
        "external_forbids/internal_forbid_counts_type_only_imports_by_default",
    ));
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    assert_forbidden_imports(
        &mut engine,
        "app/main.ts",
        &[
            (1, "private", ""),
            (2, "private", ""),
            (3, "private", ""),
            (4, "private", ""),
        ],
    );
}

#[test]
fn typescript_forbids_match_external_specifiers_at_package_boundaries() {
    let repo = forbidden_repo(
        None,
        &["app/**"],
        &[
            ("node_fs", External(&["node:fs", "fs"])),
            ("processes", External(&["node:child_process"])),
            ("crypto", External(&["node:crypto"])),
            ("scoped", External(&["@scope/secret"])),
            ("@aws-sdk/client-s3", External(&[])),
            ("express", External(&[])),
            ("secret", Local("private/**")),
        ],
    );
    repo.copy_dir(fixture_path(
        "external_forbids/typescript_forbids_match_external_specifiers_at_package_boundaries",
    ));
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(
        &mut engine,
        "app/main.ts",
        &[
            (1, "node_fs", ""),
            (2, "node_fs", ""),
            (3, "node_fs", ""),
            (4, "node_fs", ""),
            (5, "processes", ""),
            (6, "node_fs", ""),
            (7, "crypto", ""),
            (8, "scoped", ""),
            (9, "node_fs", ""),
            (10, "@aws-sdk/client-s3", ""),
            (11, "@aws-sdk/client-s3", ""),
            (12, "express", ""),
            (26, "secret", ""),
        ],
    );
}
#[test]
fn go_forbids_distinguish_workspace_packages_from_external_package_prefixes() {
    let repo = forbidden_repo(
        None,
        &["cmd/**"],
        &[
            ("secret", Local("internal/secret/**")),
            ("os/exec", External(&[])),
            (
                "upstream",
                External(&[
                    "github.com/forbidden/pkg",
                    "example.com/app/internal/secret",
                ]),
            ),
        ],
    );
    repo.copy_dir(fixture_path(
        "external_forbids/go_forbids_distinguish_workspace_packages_from_external_package_prefixes",
    ));
    let mut engine = open_engine(&repo);
    let check = |engine: &mut Engine, target| {
        let expected = [(2, target, ""), (3, "os/exec", ""), (4, "upstream", "")];
        assert_forbidden_imports(engine, "cmd/main.go", &expected);
    };
    check(&mut engine, "secret");
    repo.write("go.mod", "module example.com/new\n");
    check(&mut engine, "upstream");
    repo.remove("go.mod");
    repo.write("go.mod", "module example.com/app\n");
    check(&mut engine, "secret");
}
fn barrel_repo(barrel: &str, caller: &[&str], targets: &[(&str, Binding)]) -> TestRepo {
    let repo = forbidden_repo(None, caller, targets);
    repo.spec(
        "barrel.k",
        &kcl(&format!(
            r#"ael.Component("barrel") {{ title="Barrel", statement="Owned re-export barrel." }}
impl.Bind(ref.component("barrel")) {{ code = [impl.glob({barrel:?})] }}"#
        )),
    );
    repo
}

#[test]
fn python_forbids_follow_owned_barrels_and_match_external_modules() {
    let repo = barrel_repo(
        "gateway/__init__.py",
        &["app/**", "requests.py"],
        &[
            ("secret", Local("internal/**")),
            ("subprocess", External(&[])),
            ("os", External(&[])),
            ("urllib", External(&[])),
            ("network", External(&["httpx._client"])),
            ("requests", External(&[])),
        ],
    );
    repo.copy_dir(fixture_path(
        "external_forbids/python_forbids_follow_owned_barrels_and_match_external_modules",
    ));
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(
        &mut engine,
        "app/main.py",
        &[
            (
                1,
                "secret",
                ", re-exported at `gateway/__init__.py:1` from `internal/secret.py`",
            ),
            (2, "subprocess", ""),
            (3, "os", ""),
            (4, "urllib", ""),
            (5, "network", ""),
        ],
    );
}
#[test]
fn c_forbids_follow_owned_umbrella_headers_and_match_system_headers() {
    let repo = barrel_repo(
        "public.h",
        &["src/**", "pthread.h"],
        &[
            ("secret", Local("internal/**")),
            ("threads", External(&["<pthread.h>"])),
            ("sys/socket.h", External(&[])),
        ],
    );
    repo.copy_dir(fixture_path(
        "external_forbids/c_forbids_follow_owned_umbrella_headers_and_match_system_headers",
    ));
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(
        &mut engine,
        "src/main.c",
        &[
            (
                1,
                "secret",
                ", re-exported at `public.h:1` from `internal/secret.h`",
            ),
            (2, "threads", ""),
            (3, "sys/socket.h", ""),
        ],
    );
}
fn forwarding_repo(barrel: &str, package: &str) -> TestRepo {
    barrel_repo(barrel, &["app/**"], &[("external", External(&[package]))])
}

fn assert_forwarded_forbids(engine: &mut Engine, file: &str, expected: &[(u64, &str, &str)]) {
    let [contract] = crate::index_config::contracts(engine, [file]);
    assert!(contract.boundaries_enforced);
    let targets = contract.forbids.iter().map(|r| r.target.as_str());
    assert!(targets.eq(["component.external"]));
    assert_forbidden_imports(engine, file, expected);
}

#[test]
fn python_forbids_match_from_import_submodules() {
    let repo = forbidden_repo(
        None,
        &["app/**"],
        &[("external", External(&["urllib.request"]))],
    );
    repo.copy_dir(fixture_path(
        "external_forbids/python_forbids_match_from_import_submodules",
    ));
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(
        &mut engine,
        "app/main.py",
        &[
            (1, "external", ""),
            (2, "external", ""),
            (3, "external", ""),
        ],
    );
    repo.spec(
        "urllib.k",
        &kcl(
            r#"ael.Component("local_urllib") { title="Override", statement="Local urllib package." }
impl.Bind(ref.component("local_urllib")) { code = [impl.glob("urllib/**")] }"#,
        ),
    );
    fixture!(repo,
        "urllib/__init__.py" => "request = object()\n",
        "urllib/request.py" => "urlopen = object()\n",
    );
    assert_forbidden_imports(&mut engine, "app/main.py", &[]);
}
#[rstest]
#[case::typescript("node:fs", "node:fs", "gateway/index.ts", "app/main.ts", &[
    ("export { readFile } from 'node:fs';\nexport type { Stats } from 'node:fs';\n",
     "import { readFile } from '../gateway';\nimport type { Stats } from '../gateway';\n", true),
    ("export * from 'node:fs';\nexport const readFile = () => {};\n",
     "import { readFile, writeFile } from '../gateway';\nimport type { Stats } from '../gateway';\n", true),
    ("export * from 'node:fs';\nexport const readFile = () => {};\n",
     "import { readFile } from '../gateway';\n", false),
])]
#[case::python_named("urllib.request","urllib/request","gateway/__init__.py","app/main.py",&[
    (fixture_str!("external_forbids/barrel_shadowing/python_named/step_1/barrel.py"),
     fixture_str!("external_forbids/barrel_shadowing/python_named/step_1/caller.py"), true),
    (fixture_str!("external_forbids/barrel_shadowing/python_named/step_2/barrel.py"),
     fixture_str!("external_forbids/barrel_shadowing/python_named/step_2/caller.py"), false),
])]
#[case::python_star("subprocess","subprocess","gateway/__init__.py","app/main.py",&[
    (fixture_str!("external_forbids/barrel_shadowing/python_star/step_1/barrel.py"),
     fixture_str!("external_forbids/barrel_shadowing/python_star/step_1/caller.py"), true),
    (fixture_str!("external_forbids/barrel_shadowing/python_star/step_2/barrel.py"),
     fixture_str!("external_forbids/barrel_shadowing/python_star/step_2/caller.py"), false),
])]
fn barrel_shadowing(
    #[case] package: &str,
    #[case] origin: &str,
    #[case] gateway: &str,
    #[case] caller: &str,
    #[case] edits: &[(&str, &str, bool)],
) {
    let repo = forwarding_repo("gateway/**", package);
    let mut engine = open_engine(&repo);
    let route = format!(", re-exported at `{gateway}:1` from `{origin}`");
    let expected = [(1, "external", route.as_str())];
    for &(barrel, app, forwarded) in edits {
        repo.write(gateway, barrel).write(caller, app);
        assert_forwarded_forbids(&mut engine, caller, if forwarded { &expected } else { &[] });
    }
}
#[test]
fn c_forbids_follow_external_umbrella_includes_through_cycles() {
    let repo = forwarding_repo("gateway/**", "<stdint.h>");
    let caller = "app/main.c";
    fixture!(repo, caller => "#include \"../gateway/public.h\"\n");
    let mut engine = open_engine(&repo);
    let route = ", re-exported at `gateway/public.h:1` from `stdint.h`";
    for (public, cycle) in [
        (
            "#include <stdint.h>\n#include \"cycle.h\"\n",
            "#include \"public.h\"\n",
        ),
        (
            "#include \"cycle.h\"\n",
            "#include \"public.h\"\n#include <stdint.h>\n",
        ),
    ] {
        fixture!(repo,
            "gateway/public.h" => public,
            "gateway/cycle.h" => cycle,
        );
        assert_forwarded_forbids(&mut engine, caller, &[(1, "external", route)]);
    }
}

const GO_REPLACEMENT: &str = fixture_str!("external_forbids/shared/go_replacement/go.mod");
const GO_MAIN_MODULE: &str = "module example.com/new\n";

fn go_replacement_repo(forbidden: &str) -> TestRepo {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .copy_dir(fixture_path("external_forbids/shared/go_replacement"))
        .copy_dir(fixture_path(&format!(
            "external_forbids/shared/go_replacement_forbids_{forbidden}"
        )));
    repo
}
#[test]
fn go_forbids_use_the_selected_replacement_owner_and_external_fallback() {
    let repo = go_replacement_repo("provider");
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(&mut engine, "cmd/main.go", &[(2, "provider", "")]);
    fixture!(repo, "go.mod" => &GO_REPLACEMENT.replace("./deps/provider", "../provider"));
    assert_forbidden_imports(&mut engine, "cmd/main.go", &[(2, "external", "")]);
}
#[test]
fn absolute_go_replacements_bind_to_the_selected_checkout_revision() {
    use ael_engine::{DiffTarget, GitRev};

    let mut repo = go_replacement_repo("provider");
    fixture!(repo, "go.mod" => GO_MAIN_MODULE);
    let base = GitRev::parse(repo.commit("Allowed main-module package")).unwrap();
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(&mut engine, "cmd/main.go", &[]);

    let provider = repo.root().canonicalize().unwrap().join("deps/provider");
    fixture!(repo, "go.mod" => &GO_REPLACEMENT.replace("./deps/provider", &format!("\"{}\"", provider.display())));
    assert_forbidden_imports(&mut engine, "cmd/main.go", &[(2, "provider", "")]);
    let head = GitRev::parse(repo.commit("Forbidden checkout replacement")).unwrap();

    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir(outside.path().join("private")).unwrap();
    std::fs::write(outside.path().join("go.mod"), GO_MAIN_MODULE).unwrap();
    std::fs::write(
        outside.path().join("private/provider.go"),
        "package private\n",
    )
    .unwrap();
    fixture!(repo, "go.mod" => &GO_REPLACEMENT.replace("./deps/provider", &format!("\"{}\"", outside.path().display())));
    assert_forbidden_imports(&mut engine, "cmd/main.go", &[(2, "external", "")]);

    repo.remove("deps/provider/private/provider.go");
    let report = engine.diff(&base, &DiffTarget::Revision(head)).unwrap();
    assert!(report.has_breaking_changes(), "{report:?}");
    assert_drift(
        &report.drift_findings,
        "cmd/main.go",
        2,
        "component.provider",
    );
}
#[test]
fn go_manifest_only_diff_gates_newly_forbidden_imports() {
    use ael_engine::{DiffTarget, GitRev};

    let mut repo = go_replacement_repo("secret");
    let base = GitRev::parse(repo.commit("Allowed local replacement")).unwrap();
    let mut engine = open_engine(&repo);
    repo.write("go.mod", GO_MAIN_MODULE);
    let worktree = engine.diff(&base, &DiffTarget::Worktree).unwrap();
    let head = GitRev::parse(repo.commit("Forbidden main-module package")).unwrap();
    let revision = engine
        .diff(&base, &DiffTarget::Revision(head.clone()))
        .unwrap();
    for report in [worktree, revision] {
        assert!(report.has_breaking_changes(), "{report:?}");
        assert_drift(&report.drift_findings, "cmd/main.go", 2, "component.secret");
    }
    let reverse = engine.diff(&head, &DiffTarget::Revision(base)).unwrap();
    assert!(reverse.drift_findings.is_empty(), "{reverse:?}");
    assert!(!reverse.has_breaking_changes(), "{reverse:?}");
}
#[test]
fn empty_kcl_package_shadowing_invalidates_warm_checks() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture_path(
        "external_forbids/empty_kcl_package_shadowing_invalidates_warm_checks",
    ));
    let config = || EngineConfig::new(repo.root());
    let mut warm = Engine::new(config()).unwrap();
    let shadow = repo.root().join(".ael/ext/labels");
    for shadowed in [false, true, false] {
        if shadowed {
            std::fs::create_dir(&shadow).unwrap();
        } else if shadow.exists() {
            std::fs::remove_dir(&shadow).unwrap();
        }
        let options = CheckOptions::default();
        let cold = Engine::new(config()).unwrap().check(&options).unwrap();
        assert_eq!(cold.error_count() > 0, shadowed, "{cold:?}");
        let warm = warm.check(&options).unwrap();
        assert_eq!(warm.passed(), cold.passed());
        assert_eq!(warm.diagnostics(), cold.diagnostics());
    }
}
#[test]
fn typescript_reexports_keep_external_origins_for_runtime_requests() {
    let repo = forwarding_repo("gateway/**", "node:fs");
    let mut engine = open_engine(&repo);

    // A star re-export keeps every package origin, so the value import is forbidden.
    repo.copy_dir(fixture_path(
        "external_forbids/typescript_reexports_keep_external_origins_for_runtime_requests",
    ));
    assert_forwarded_forbids(
        &mut engine,
        "app/main.ts",
        &[(
            1,
            "external",
            ", re-exported at `gateway/index.ts:2` from `node:fs`",
        )],
    );

    // Both requests are runtime imports, even though Stats is forwarded as a type.
    fixture!(repo,
        "gateway/index.ts" => "export { type Stats, readFile } from 'node:fs';\nexport const local = 1;\n",
        "app/main.ts" => "import { local, Stats } from '../gateway';\nimport { readFile } from '../gateway';\n",
    );
    let route = ", re-exported at `gateway/index.ts:1` from `node:fs`";
    assert_forwarded_forbids(
        &mut engine,
        "app/main.ts",
        &[(1, "external", route), (2, "external", route)],
    );
}
#[test]
fn python_forbidden_dep_message_names_the_dotted_module_path() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture_path(
        "external_forbids/python_forbidden_dep_message_names_the_dotted_module_path",
    ));
    let mut engine = open_engine(&repo);
    let report = engine.check(&CheckOptions::default()).unwrap();
    let messages: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|diag| diag.rule == Rule::ArchForbiddenDep)
        .map(|diag| diag.message.as_str())
        .collect();
    assert_eq!(messages.len(), 5, "{messages:?}");
    for expected in [
        "`app/cli/main.py` (component.cli) imports `app.web.server` (component.web)",
        "`app/cli/relative.py` (component.cli) imports `..web` (component.web)",
        "`app/cli/static_absolute.py` (component.cli) imports `app.web` (component.web)",
        "`app/cli/static_relative.py` (component.cli) imports `..web` (component.web)",
        "`app/cli/init_symbol.py` (component.cli) imports `..root_fn` (component.root)",
    ] {
        assert!(
            messages.iter().any(|m| m.starts_with(expected)),
            "{messages:?}"
        );
    }
    assert!(
        messages
            .iter()
            .all(|m| !m.contains(" import ") && !m.contains("imports `..`")),
        "{messages:?}"
    );
}

#[test]
fn python_literal_runtime_imports_are_forbidden_like_static_ones() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture_path(
        "external_forbids/python_literal_runtime_imports_are_forbidden_like_static_ones",
    ));
    let report = open_engine(&repo).check(&CheckOptions::default()).unwrap();
    let mut lines: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|diag| diag.rule == Rule::ArchForbiddenDep)
        .map(|diag| diag.loc.as_ref().unwrap().line)
        .collect();
    lines.sort_unstable();
    assert_eq!(lines, [2, 3], "{report:?}");
}

fn tools_repo() -> TestRepo {
    let repo = repo_ignoring("ignored/**");
    repo.copy_dir(fixture_path("external_forbids/shared/tools_repo"));
    repo
}
#[test]
fn python_module_imports_forbid_only_the_attributes_the_importer_reads() {
    let repo = tools_repo();
    let mut engine = open_engine(&repo);
    // `tools/cli.py` answers for its own `subprocess` import.
    assert_forbidden_imports(&mut engine, "app/main.py", &[]);
    fixture!(repo, "app/main.py" => "from tools import cli\ncli.subprocess.run()\n");
    assert_forbidden_imports(
        &mut engine,
        "app/main.py",
        &[(
            1,
            "external",
            ", re-exported at `tools/cli.py:1` from `subprocess`",
        )],
    );
}
#[test]
fn python_type_checking_imports_are_not_runtime_forbidden_deps() {
    let repo = forbidden_repo(
        Some("ignored/**"),
        &["app/**"],
        &[
            ("external", External(&["subprocess"])),
            ("secret", Local("internal/**")),
        ],
    );
    repo.copy_dir(fixture_path(
        "external_forbids/python_type_checking_imports_are_not_runtime_forbidden_deps",
    ));
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(&mut engine, "app/main.py", &[(10, "external", "")]);
    let refs = engine
        .scan_refs_report(&ael_engine::RefsScanOptions {
            target: "internal/secret.py".into(),
            direction: ael_engine::RefsDirection::Both,
        })
        .unwrap();
    let incoming: Vec<_> = refs
        .incoming_production
        .items
        .iter()
        .map(|row| (row.file.as_str(), row.line, row.type_only))
        .collect();
    assert_eq!(
        incoming,
        vec![
            ("app/main.py", 5, Some(true)),
            ("app/main.py", 8, Some(true))
        ]
    );
}

fn python_project() -> TestRepo {
    let repo = boundary("app/**", "code = [impl.glob('libs/**')]", "");
    fixture!(repo,
        "libs/secret/src/vault/__init__.py" => "def hidden(): pass\n",
        "app/main.py" => "from vault import hidden\n",
    );
    repo
}

const PROJECT: &str = "libs/secret/pyproject.toml";
const VAULT: &str = "[project]\nname = \"vault\"\n";

#[rstest]
#[case::python(python_project(), "app/main.py", PROJECT, VAULT, 1)]
#[case::go(
    go_project(),
    "app/main.go",
    "go.work",
    fixture_str!("external_forbids/live_manifest/go/go.work"),
    2
)]
fn live_manifest(
    #[case] repo: TestRepo,
    #[case] file: &str,
    #[case] manifest: &str,
    #[case] body: &str,
    #[case] line: u64,
) {
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(&mut engine, file, &[]);
    repo.write(manifest, body);
    assert_forbidden_imports(&mut engine, file, &[(line, "secret", "")]);
    repo.remove(manifest);
    assert_forbidden_imports(&mut engine, file, &[]);
}

fn go_project() -> TestRepo {
    let repo = boundary("app/**", "code = [impl.glob('lib/**')]", "");
    fixture!(repo,
        "app/go.mod" => "module example.com/app\n",
        "app/main.go" => "package main\nimport \"example.com/lib/secret\"\n",
        "lib/go.mod" => "module example.com/lib\n",
        "lib/secret/secret.go" => "package secret\n",
    );

    repo
}
#[rstest]
#[case::manifest(python_project(), PROJECT, VAULT, "secret")]
#[case::attribute(
    tools_repo(),
    "app/main.py",
    fixture_str!("external_forbids/python_diff/attribute/main.py"),
    "external"
)]
fn python_diff(
    #[case] mut repo: TestRepo,
    #[case] path: &str,
    #[case] body: &str,
    #[case] target: &str,
) {
    use ael_engine::DiffTarget::*;
    let base = commit(&mut repo);
    let mut engine = open_engine(&repo);
    repo.write(path, body);
    let worktree = engine.diff(&base, &Worktree).unwrap();
    let head = commit(&mut repo);
    let revision = engine.diff(&base, &Revision(head.clone())).unwrap();
    for report in [worktree, revision] {
        if path == PROJECT {
            assert!(report.has_breaking_changes());
        }
        assert_drift(
            &report.drift_findings,
            "app/main.py",
            1,
            &format!("component.{target}"),
        );
    }
    if path == PROJECT {
        let reverse = engine.diff(&head, &Revision(base)).unwrap();
        assert!(reverse.drift_findings.is_empty());
    }
}
#[test]
fn pnpm_workspace_package_import_triggers_forbidden_dep_and_not_external() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture_path(
        "external_forbids/pnpm_workspace_package_import_triggers_forbidden_dep_and_not_external",
    ));

    let mut engine = open_engine(&repo);
    let report = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        report.diagnostics().iter().any(|d| {
            d.rule == Rule::ArchForbiddenDep
                && d.loc
                    .as_ref()
                    .is_some_and(|l| l.file.to_string_lossy() == "apps/game/src/view-state.ts")
                && d.message.contains("component.engine")
        }),
        "expected arch/forbidden-dep on workspace import, got: {:?}",
        report.diagnostics()
    );

    let scan = engine.scan().unwrap();
    let external: Vec<&str> = scan
        .external_imports
        .items
        .iter()
        .flat_map(|g| g.imports.iter().map(String::as_str))
        .collect();
    assert!(
        !external.iter().any(|imp| imp.contains("@scf99/engine")),
        "workspace package should not appear in external imports: {external:?}"
    );
    assert!(
        external.contains(&"react"),
        "real external package should still appear in external imports: {external:?}"
    );
}
#[test]
fn cargo_registry_packages_take_precedence_over_siblings() {
    let caller = "crates/app/src/lib.rs";
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture_path(
        "external_forbids/cargo_registry_packages_take_precedence_over_siblings/base",
    ));
    let mut engine = open_engine(&repo);
    for step in ["version", "workspace"] {
        repo.copy_dir(fixture_path(&format!(
            "external_forbids/cargo_registry_packages_take_precedence_over_siblings/{step}"
        )));
        assert_forbidden_imports(
            &mut engine,
            caller,
            &[(1, "http", ""), (2, "serialization", "")],
        );
    }
}

#[test]
fn shadowed_typing_guards_keep_external_dependencies() {
    let repo = forbidden_repo(
        None,
        &["app/**"],
        &[("external", External(&["subprocess"]))],
    );
    repo.copy_dir(fixture_path(
        "external_forbids/shadowed_typing_guards_keep_external_dependencies",
    ));
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(
        &mut engine,
        "app/main.py",
        &[(5, "external", ""), (7, "external", "")],
    );
}
#[test]
fn forwarded_type_export_cannot_hide_a_runtime_request() {
    let repo = forwarding_repo("gateway/**", "node:fs");
    fixture!(repo,
        "gateway/index.ts" => "export type { Stats } from 'node:fs';",
        "app/main.ts" => "import type { Stats } from '../gateway';\n\
             import { Stats as Value } from '../gateway';",
    );
    let mut engine = open_engine(&repo);
    assert_forwarded_forbids(
        &mut engine,
        "app/main.ts",
        &[(
            2,
            "external",
            ", re-exported at `gateway/index.ts:1` from `node:fs`",
        )],
    );
}
#[test]
fn workspace_forbids_follow_conditional_exports_and_mixed_cycles() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture_path(
        "external_forbids/workspace_forbids_follow_conditional_exports_and_mixed_cycles",
    ));
    // Local ownership boundaries still apply to declaration files.
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(
        &mut engine,
        "app/main.ts",
        &[
            (1, "types", ""),
            (2, "runtime", ""),
            (
                3,
                "runtime",
                ", re-exported at `gateway/index.ts:1` from `packages/pkg/runtime.ts`",
            ),
        ],
    );
}
#[test]
fn nested_primary_owner_imports_are_not_parent_forbidden_deps() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture_path(
        "external_forbids/nested_primary_owner_imports_are_not_parent_forbidden_deps",
    ));
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(
        &mut engine,
        "src/modules/feed/index.ts",
        &[(1, "vault", "")],
    );

    fixture!(repo,
        "src/modules/feed/index.ts" => "export const feed = 1;\n",
        "src/modules/vault/config.ts" => "import fs from 'node:fs';\nexport const key = fs;\n",
    );
    assert_forwarded_forbids(
        &mut engine,
        "src/modules/vault/config.ts",
        &[(1, "external", "")],
    );
}

#[test]
fn explicit_type_only_star_exports_and_mixed_barrel_chains_preserve_value_checks() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).copy_dir(fixture_path("external_forbids/explicit_type_only_star_exports_and_mixed_barrel_chains_preserve_value_checks"));
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.check(&CheckOptions::default()).unwrap();
    let mut actual: Vec<_> = report
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic.rule, Rule::ArchForbiddenDep, "{report:?}");
            let loc = diagnostic.loc.as_ref().unwrap();
            (loc.file.to_string_lossy().replace('\\', "/"), loc.line)
        })
        .collect();
    actual.sort();
    let expected = [
        ("app/main.ts", 3),
        ("app/main.ts", 4),
        ("app/main.ts", 7),
        ("app/value-barrel.ts", 1),
        ("strict/main.ts", 1),
        ("strict/main.ts", 2),
        ("strict/main.ts", 3),
    ];
    assert_eq!(
        actual,
        expected.map(|(file, line)| (file.to_string(), line)),
        "{report:?}"
    );
}

#[test]
fn exempt_type_import_on_a_value_violation_line_is_not_a_precedent_request() {
    use ael_engine::BoundWorkspace;
    let repo = TestRepo::new();
    repo.write(
        "app/bad.ts",
        "import type {TypeName} from '../private/api'; import {ValueName} from '../private/api';",
    )
    .write(
        "app/good.ts",
        "import type {TypeName, ValueName} from '../allowed/api';",
    )
    .write(
        "private/api.ts",
        "export type TypeName = string; export const ValueName = 1;",
    )
    .write(
        "allowed/api.ts",
        "export type TypeName = string; export type ValueName = string;",
    );
    let entity = |value: serde_json::Value| {
        ael_model::Entity::from_raw_map(value.as_object().unwrap().clone()).unwrap()
    };
    let graph = super::graph(
        vec![
            entity(
                serde_json::json!({"kind":"component","id":"caller","title":"Caller","statement":"Caller.","forbids":[{"target":{"kind":"component","id":"private"},"reason":"Rank","allow_explicit_type_only_imports":true}]}),
            ),
            super::entity(serde_json::json!({"kind":"component","id":"private"})),
            super::entity(serde_json::json!({"kind":"component","id":"allowed"})),
        ],
        vec![
            super::bind_code("caller", &["app/**"]),
            super::bind_code("private", &["private/**"]),
            super::bind_code("allowed", &["allowed/**"]),
        ],
    );
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &graph, &index);
    let diagnostic = ael_model::Diagnostic::new(Rule::ArchForbiddenDep, "fixture")
        .with_entity(ael_model::EntityKey::new(
            ael_model::EntityKind::Component,
            "caller",
        ))
        .with_loc(Some(ael_model::SourceLoc {
            file: "app/bad.ts".into(),
            line: 1,
        }));
    assert!(bound.forbidden_dep_precedent(&diagnostic).is_none());
}
