use crate::{
    index_config::{boundary, commit, configure},
    open_engine,
};
use ael_engine::{CheckOptions, Engine, EngineConfig};
use ael_model::Rule;
use ael_testkit::{TestRepo, kcl};
use rstest::rstest;

fn repo_ignoring(path: &str) -> TestRepo {
    let repo = TestRepo::new();
    configure(&repo, &format!("ignore = [{path:?}]"));
    repo
}
fn spec(repo: &TestRepo, body: &str) {
    repo.with_kcl_mod("repo", &[]).spec("system.k", &kcl(body));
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
    let schema = |binding: &Binding| match binding {
        Local(_) => "Component",
        External(_) => "Extern",
    };
    let forbids = targets
        .iter()
        .map(|(id, binding)| format!("ref.{}({id:?})", schema(binding)))
        .collect::<Vec<_>>()
        .join(", ");
    let mut body = format!(
        r#"ael.Component("caller") {{ title="Caller", statement="Caller.", forbids=[{forbids}], binds = [impl.Bind {{code = [impl.Glob(g) for g in {caller:?}]}}] }}
"#
    );
    for &(id, ref binding) in targets {
        let schema = schema(binding);
        let binds = match binding {
            Local(glob) => format!("impl.Bind {{code = [impl.Glob({glob:?})]}}"),
            External([]) => String::new(),
            External(names) => format!(
                "impl.Bind {{code = [{}]}}",
                names
                    .iter()
                    .map(|name| format!("impl.Package({name:?})"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        writeln!(
            body,
            r#"ael.{schema}("{id}") {{ title="Fixture", statement="Dependency.", binds=[{binds}] }}"#
        )
        .unwrap();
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
/// Every `arch/forbidden-dep` finding as `(file, line, target component)`, sorted.
fn forbidden_imports(engine: &mut Engine) -> Vec<(String, u64, String)> {
    let report = engine.check(&CheckOptions::default()).unwrap();
    let mut findings: Vec<_> = report
        .diagnostics()
        .iter()
        .map(|diag| {
            assert_eq!(diag.rule, Rule::ArchForbiddenDep, "{report:?}");
            let loc = diag.loc.as_ref().unwrap();
            // "`file` (component.caller) imports `x` (component.target), which ..."
            let target = diag.message.split("(component.").nth(2).unwrap();
            let target = target.split([')', ',']).next().unwrap();
            let file = loc.file.to_string_lossy().replace('\\', "/");
            (file, loc.line, target.to_owned())
        })
        .collect();
    findings.sort();
    findings
}
/// `forbids` covers dependencies that exist when the program runs. An import that is certain to be
/// erased never counts, whatever its language and wherever its target lives.
#[test]
fn forbids_ignore_erased_imports_of_repo_files_and_external_packages() {
    let repo = forbidden_repo(
        None,
        &["app/**"],
        &[
            ("private", Local("private/**")),
            ("fs", External(&["node:fs"])),
            ("subprocess", External(&[])),
        ],
    );
    fixture!(repo,
        "private/api.ts" => "export type Secret = string;\nexport class Vault {}\n",
        "private/secret.py" => "class Task: ...\n",
        // Lines 2 and 5 name a class, so only the syntax says that the import is erased.
        "app/erased.ts" => "import type { Secret } from '../private/api';
import type { Vault } from '../private/api';
import type * as Api from '../private/api';
export type { Secret } from '../private/api';
export type { Vault } from '../private/api';
type Q = typeof import('../private/api');
type I = import('../private/api').Vault;
import type { Stats } from 'node:fs';
import type * as Fs from 'node:fs';
export type { Stats } from 'node:fs';
type F = typeof import('node:fs');
type S = import('node:fs').Stats;
import type Legacy = require('node:fs');
",
        "app/erased.py" => "from typing import TYPE_CHECKING
if TYPE_CHECKING:
    from private.secret import Task
    import subprocess
",
        // `import { type T }` is emitted as `import {}` under `verbatimModuleSyntax`.
        "app/inline.ts" => "import { type Secret } from '../private/api';
export { type Secret } from '../private/api';
import { type Stats } from 'node:fs';
export { type Stats } from 'node:fs';
",
        "app/value.ts" => "import { Vault } from '../private/api';
import { readFile } from 'node:fs';
const kind = typeof import('node:fs');
",
        "app/value.py" => "from typing import TYPE_CHECKING
if TYPE_CHECKING:
    pass
else:
    import subprocess
from private.secret import Task
",
    );
    let mut engine = open_engine(&repo);
    assert_eq!(
        forbidden_imports(&mut engine),
        [
            ("app/inline.ts", 1, "private"),
            ("app/inline.ts", 2, "private"),
            ("app/inline.ts", 3, "fs"),
            ("app/inline.ts", 4, "fs"),
            ("app/value.py", 5, "subprocess"),
            ("app/value.py", 6, "private"),
            ("app/value.ts", 1, "private"),
            ("app/value.ts", 2, "fs"),
            ("app/value.ts", 3, "fs"),
        ]
        .map(|(file, line, target)| (file.to_owned(), line, target.to_owned()))
    );
}

#[test]
fn rust_cfg_test_module_files_do_not_count_as_production_importers() {
    let repo = forbidden_repo(None, &["src/**"], &[("http", External(&["http"]))]);
    fixture!(repo,
        "Cargo.toml" => "[package]\nname='demo'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nhttp='1'",
        "src/lib.rs" => "pub mod ui;\n",
        "src/ui/mod.rs" => "pub fn draw() {}\n#[cfg(test)]\nmod tests;\n",
        "src/ui/tests.rs" => "use http::StatusCode;\nuse crate::ui::draw;\n#[test]\nfn ok_is_a_success() { let _ = draw(); assert!(StatusCode::OK.is_success()); }\n",
    );
    let mut engine = open_engine(&repo);
    assert_forbidden_imports(&mut engine, "src/ui/tests.rs", &[]);
    assert_eq!(
        engine.cached_index().unwrap().role("src/ui/tests.rs"),
        Some(ael_ast::Role::Test)
    );
    let refs = engine
        .scan_refs_report(&ael_engine::RefsScanOptions {
            target: "src/ui/mod.rs".into(),
            direction: ael_engine::RefsDirection::In,
        })
        .unwrap();
    assert!(refs.incoming_production.items.is_empty(), "{refs:?}");
    assert!(
        refs.incoming_tests
            .items
            .iter()
            .any(|row| row.file == "src/ui/tests.rs" && row.line == 2),
        "{refs:?}"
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
    fixture!(repo,
        "app/fs.ts" => "export const local = true;",
        "private/secret.ts" => "export const secret = true;",
        "app/main.ts" => r#"import fs from 'node:fs';
import { readFile } from 'node:fs/promises';
import 'fs';
import 'fs/promises';
import('node:child_process');
import(`node:fs`);
export * from 'node:crypto';
import '@scope/secret/sub';
require('fs');
import '@aws-sdk/client-s3';
import '@aws-sdk/client-s3/subpath';
import 'express';
import 'hono/utils';
import 'zod';
import 'fs-extra';
import 'node:fs-extra';
import '@scope/secret-extra/sub';
import type { Stats } from 'node:fs';
import { type ReadStream } from 'fs';
type Crypto = typeof import('node:crypto');
export type { Stats } from 'node:fs';
function f(require: (s: string) => void) { require('fs'); }
import './fs';
import '/fs';
import '../../fs';
import { secret } from '../private/secret';
import 'former_fs';
"#,
    );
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
            (19, "node_fs", ""),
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
    fixture!(repo,
        "go.mod" => "module example.com/app\n",
        "internal/secret/secret.go" => "package secret\n",
        "cmd/main.go" => r#"package main
import "example.com/app/internal/secret"
import "os/exec"
import "github.com/forbidden/pkg/client"
import "github.com/forbidden/pkgextra"
import "fmt"
"#,
    );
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
            r#"ael.Component("barrel") {{ title="Barrel", statement="Owned re-export barrel.", binds = [impl.Bind {{code = [impl.Glob({barrel:?})]}}] }}"#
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
    fixture!(repo,
        "gateway/__init__.py" => "from internal.secret import hidden\n",
        "internal/secret.py" => "def hidden():\n    return 1\n",
        "requests.py" => "def get():\n    return 2\n",
        "app/main.py" => "from gateway import hidden\nfrom subprocess import run\nimport os.path\n\
             import urllib.request\nimport httpx._client\nfrom requests import get\nimport urllib3\n",
    );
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
    fixture!(repo,
        "public.h" => "#include \"internal/secret.h\"\n",
        "internal/secret.h" => "int hidden(void);\n",
        "pthread.h" => "int local_thread(void);\n",
        "src/main.c" => "#include \"public.h\"\n#include <pthread.h>\n#include <sys/socket.h>\n\
             #include \"pthread.h\"\n#include <stdint.h>\n#include <sys/socket.h.extra>\n",
    );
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
    fixture!(repo, "app/main.py" => "import urllib.request\nfrom urllib import request\nfrom urllib import request as client\nfrom urllib import parse\n");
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
    repo.write_fixture(
        r#"
            //- .ael/urllib.k
            ael.Component("local_urllib") { title="Override", statement="Local urllib package.", binds = [impl.Bind {code = [impl.Glob("urllib/**")]}] }
        "#,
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
    ("from urllib.request import urlopen\n__all__ = []\n",
     "from gateway import urlopen\nfrom gateway import *\n",true),
    ("from urllib.request import urlopen\n__all__ = []\ndef urlopen(): pass\ndef subprocess(): pass\n",
     "from gateway import urlopen\nfrom gateway import *\n",false),
])]
#[case::python_star("subprocess","subprocess","gateway/__init__.py","app/main.py",&[
    ("import subprocess\n__all__ = ['subprocess']\n","from gateway import *\n",true),
    ("import subprocess\n__all__ = ['subprocess']\ndef urlopen(): pass\ndef subprocess(): pass\n",
     "from gateway import *\n",false),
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

const GO_REPLACEMENT: &str = "module example.com/old\n\nrequire example.com/new v0.0.0\nreplace example.com/new => ./deps/provider\n";
const GO_MAIN_MODULE: &str = "module example.com/new\n";

fn go_replacement_repo(forbidden: &str) -> TestRepo {
    let repo = TestRepo::new();
    let body = format!(
        r#"ael.Component("caller") {{
    title="Fixture"
    statement="Caller."
    forbids=[ref.Component("{forbidden}"),ref.Extern("external")]
    binds = [impl.Bind {{code = [impl.Glob("cmd/**")]}}]
}}
ael.Component("secret") {{ title="Fixture", statement="Secret.", binds = [impl.Bind {{code = [impl.Glob("private/**")]}}] }}
ael.Component("provider") {{ title="Fixture", statement="Provider.", binds = [impl.Bind {{code = [impl.Glob("deps/provider/**")]}}] }}
ael.Extern("external") {{ title="Fixture", statement="Remote dependency.", binds = [impl.Bind {{code = [impl.Package("example.com/new")]}}] }}"#
    );
    spec(&repo, &body);
    fixture!(repo,
        "go.mod" => GO_REPLACEMENT,
        "deps/provider/go.mod" => "module example.com/new\n",
        "deps/provider/private/provider.go" => "package private\n",
        "private/secret.go" => "package private\n",
        "cmd/main.go" => "package main\nimport _ \"example.com/new/private\"\n",
    );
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
    repo.with_kcl_mod("repo", &[])
        .spec("ext/labels.k", "text = \"A component.\"\n")
        .spec(
            "system.k",
            "import ael\nimport ext.labels\nael.Component(\"core\") { title = \"Fixture\", statement = labels.text }\n",
        );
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

    // A star re-export keeps every package origin for value imports, while an inline `type`
    // specifier is erased at compile time and does not pull in the re-exported package.
    fixture!(repo,
        "gateway/index.ts" => "export * from 'node:path';\nexport * from 'node:fs';\nexport const local = 1;\n",
        "app/main.ts" => "import { readFile } from '../gateway';\nimport { local, type Stats } from '../gateway';\nimport { local as other } from '../gateway';\n",
    );
    let route = ", re-exported at `gateway/index.ts:2` from `node:fs`";
    assert_forwarded_forbids(&mut engine, "app/main.ts", &[(1, "external", route)]);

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
    spec(
        &repo,
        r#"ael.Component("root") { title="Root", statement="Package entry point.", binds = [impl.Bind {code = [impl.Glob("app/__init__.py")]}] }
ael.Component("web") { title="Web", statement="Target.", binds = [impl.Bind {code = [impl.Glob("app/web/**")]}] }
ael.Component("cli") {
    title="Cli"
    statement="Caller."
    forbids=[ref.Component("web"), ref.Component("root")]
    binds = [impl.Bind {code = [impl.Glob("app/cli/**")]}]
}"#,
    );
    fixture!(repo,
        "pyproject.toml" => "[project]\nname = \"app\"\n",
        "app/__init__.py" => "def root_fn():\n    return 0\n",
        "app/cli/__init__.py" => "",
        "app/web/__init__.py" => "def run():\n    return 1\n",
        "app/web/server.py" => "def serve():\n    return 1\n",
        "app/web/routes.py" => "def route():\n    return 2\n",
        "app/cli/main.py" => "from app.web.server import serve\n",
        "app/cli/relative.py" => "from ..web import routes\n",
        "app/cli/static_absolute.py" => "import app.web\n",
        "app/cli/static_relative.py" => "from .. import web\n",
        "app/cli/init_symbol.py" => "from .. import root_fn\n",
    );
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
    spec(
        &repo,
        r#"ael.Component("plugins") { title="Plugins", statement="Target.", binds = [impl.Bind {code = [impl.Glob("app/plugins/**")]}] }
ael.Component("core") {
    title="Core"
    statement="Caller."
    forbids=[ref.Component("plugins")]
    binds = [impl.Bind {code = [impl.Glob("app/core/**")]}]
}"#,
    );
    fixture!(repo,
        "pyproject.toml" => "[project]\nname = \"app\"\n",
        "app/plugins/__init__.py" => "def run():\n    return 1\n",
        "app/core/loader.py" => "import importlib\nimportlib.import_module(\"app.plugins\")\n__import__(\"app.plugins\")\n",
    );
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
    repo.write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("caller") {
                title="Fixture"
                statement="Caller."
                forbids=[ref.Extern("external")]
                binds = [impl.Bind {code = [impl.Glob("app/**")]}]
            }
            ael.Component("tools") { title="Fixture", statement="Tools.", binds = [impl.Bind {code = [impl.Glob("tools/**")]}] }
            ael.Extern("external") { title="Fixture", statement="External dependency.", binds = [impl.Bind {code = [impl.Package("subprocess")]}] }
        "#,
    );
    fixture!(repo,
        "tools/__init__.py" => "",
        "tools/cli.py" => "import subprocess\ndef run(): pass\n",
        "app/main.py" => "from tools import cli\ncli.run()\n",
    );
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
    fixture!(repo,
        "internal/secret.py" => "def hidden(): pass\n",
        "app/main.py" => "import typing as t\nfrom typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    \
         from subprocess import Popen\n    from internal.secret import hidden\n\
         if t.TYPE_CHECKING:\n    import subprocess\n    from internal.secret import Task\n\
         else:\n    import subprocess as runtime\n",
    );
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
    let repo = boundary("app/**", "code = [impl.Glob('libs/**')]", "");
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
    "go 1.22\n\nuse ./app\nuse ./lib\n",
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
    let repo = boundary("app/**", "code = [impl.Glob('lib/**')]", "");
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
    "from tools import cli\ncli.run()\ncli.subprocess.run()\n",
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
    spec(
        &repo,
        r#"ael.Component("engine") {
    title="Engine"
    statement="Simulation engine."
    binds = [impl.Bind {code = [impl.Glob("packages/engine/src/**")]}]
}
ael.Component("client") {
    title="Client"
    statement="Game client."
    forbids=[ref.Component("engine")]
    binds = [impl.Bind {code = [impl.Glob("apps/game/src/**")]}]
}"#,
    );
    fixture!(repo,
        "pnpm-workspace.yaml" => "packages:\n  - 'packages/*'\n  - 'apps/*'\n  - 'models/*'\n",
        "packages/engine/package.json" => r#"{ "name": "@scf99/engine", "exports": { ".": "./src/index.ts" } }"#,
        "packages/engine/src/index.ts" => "export function simulate() { return 42; }\n",
        "apps/game/src/view-state.ts" => "import { simulate } from '@scf99/engine';\nimport React from 'react';\nexport const state = simulate();\n",
    );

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
    spec(
        &repo,
        r#"ael.Component("app") {
    title="App"
    statement="Caller."
    forbids=[ref.Component("sibling"),ref.Extern("http"),ref.Extern("serialization")]
    binds = [impl.Bind {code = [impl.Glob("crates/app/**")]}]
}
ael.Component("sibling") { title="Sibling", statement="Local client.", binds = [impl.Bind {code = [impl.Glob("crates/http_util/**")]}] }
ael.Extern("http") { title="HTTP", statement="Remote client.", binds = [impl.Bind {code = [impl.Package("http_util")]}] }
ael.Extern("serialization") { title="Serialization", statement="Encoding.", binds = [impl.Bind {code = [impl.Package("serde")]}] }"#,
    );
    fixture!(repo,
        "Cargo.toml" => "[workspace.dependencies]\nhttp_util = '1.0'",
        "crates/http_util/Cargo.toml" => "[package]\nname = 'http_util'",
        "crates/http_util/src/lib.rs" => "pub struct Client;",
        caller => "use http_util::Client;\nuse my_serde::Serialize;",
    );
    let mut engine = open_engine(&repo);
    for dep in ["'1.0'", "{ workspace = true }"] {
        repo.write("crates/app/Cargo.toml", &format!(
            "[package]\nname = 'app'\n[dependencies]\nhttp_util = {dep}\nmy_serde = {{ package = 'serde', version = '1' }}"
        ));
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
    fixture!(repo, "app/main.py" => "from typing_extensions import TYPE_CHECKING as TC
if TC: import subprocess
import typing
typing = fake
if typing.TYPE_CHECKING: import subprocess
if TC: import subprocess
else: import subprocess");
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
    repo.with_kcl_mod("repo", &[]);
    repo.write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("caller") {
                title="Fixture"
                statement="Caller."
                forbids=[ref.Component("runtime"),ref.Component("types")]
                binds = [impl.Bind {code = [impl.Glob("app/**")]}]
            }
            ael.Component("gateway") { title="Fixture", statement="Gateway.", binds = [impl.Bind {code = [impl.Glob("gateway/**")]}] }
            ael.Component("runtime") { title="Fixture", statement="Runtime.", binds = [impl.Bind {code = [impl.Glob("packages/pkg/runtime.ts")]}] }
            ael.Component("types") { title="Fixture", statement="Types.", binds = [impl.Bind {code = [impl.Glob("packages/pkg/types.d.ts")]}] }
        "#,
    );
    fixture!(repo,
        "package.json" => r#"{"workspaces":["packages/*"]}"#,
        "packages/pkg/package.json" => r#"{"name":"pkg","exports":{".":{"types":"./types.d.ts","default":"./runtime.ts"}}}"#,
        "packages/pkg/types.d.ts" => "export interface T {}",
        "packages/pkg/runtime.ts" => "export const T = 1;",
        "gateway/index.ts" => "export * from './next';",
        "gateway/next.ts" => "export * from './index';\nexport type { T } from '../packages/pkg/runtime';",
        "app/main.ts" => "import { type T } from 'pkg';\n\
         import { T as Value } from 'pkg';\n\
         import { T as Forwarded } from '../gateway';",
    );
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
    spec(
        &repo,
        r#"ael.Component("modules") {
    title="Modules"
    statement="Optional features."
    forbids=[ref.Component("vault"),ref.Extern("external")]
    binds = [impl.Bind {code = [impl.Glob("src/modules/**")]}]
}
ael.Component("vault") {
    title="Vault"
    statement="Holds the credential."
    parent=ref.Component("modules")
    binds = [impl.Bind {code = [impl.Glob("src/modules/vault/**")]}]
}
ael.Extern("external") { title="External", statement="External dependency.", binds = [impl.Bind {code = [impl.Package("node:fs")]}] }"#,
    );
    fixture!(repo,
        "src/modules/vault/config.ts" => "export const key = \"k\";\n",
        "src/modules/vault/index.ts" => "import { key } from \"./config\";\nexport const open = () => key;\n",
        "src/modules/feed/index.ts" => "import { open } from \"../vault/index\";\nexport const feed = open;\n",
    );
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
    repo.with_kcl_mod("repo", &[]).write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("caller") {
                title = "Caller", statement = "Caller."
                forbids = [ref.Component("private", reason = "Rank")]
                binds = [impl.Bind {code = [impl.Glob("app/**")]}]
            }
            ael.Component("strict") {
                title = "Strict"
                statement = "Strict."
                forbids = [ref.Component("private")]
                binds = [impl.Bind {code = [impl.Glob("strict/**")]}]
            }
            ael.Component("private") {title = "Private", statement = "Private.", binds = [impl.Bind {code = [impl.Glob("private/**")]}]}
            ael.Component("allowed") {title = "Allowed", statement = "Allowed.", binds = [impl.Bind {code = [impl.Glob("allowed/**")]}]}

            //- private/api.ts
            export type Secret = string; export const value = 1;

            //- allowed/api.ts
            export const safe = 1;

            //- app/mixed.ts
            export type * from '../private/api';
            export {safe} from '../allowed/api';

            //- app/namespace.ts
            export type * as Types from '../private/api';

            //- app/value-barrel.ts
            export {value} from '../private/api';

            //- app/main.ts
            export type * from '../private/api';
            export type * as Types from '../private/api';
            export {type Secret} from '../private/api';
            const pending = import('../private/api');
            import type {Secret} from './mixed';
            import {safe} from './mixed';
            import {value} from './value-barrel';
            import type {Types} from './namespace';

            //- strict/main.ts
            export type * from '../private/api';
            export type * as Types from '../private/api';
            import type {Secret} from '../app/mixed';
            import {safe} from '../app/mixed';
        "#,
    );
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
    ];
    assert_eq!(
        actual,
        expected.map(|(file, line)| (file.to_string(), line)),
        "{report:?}"
    );
}

#[test]
fn erased_import_on_a_value_violation_line_is_not_a_precedent_request() {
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
                serde_json::json!({"kind":"component","id":"caller","title":"Caller","statement":"Caller.","forbids":[{"kind":"component","id":"private","reason":"Rank"}]}),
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
