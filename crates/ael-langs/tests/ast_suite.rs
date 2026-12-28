pub mod support;
use std::collections::BTreeSet;

use ael_ast::{AnchorTarget, SymbolIndex, SymbolSpan};
use ael_testkit::fixture_str;
use support::TestRepo;

macro_rules! pairs {
    ($($key:expr => $value:expr),+ $(,)?) => {
        &[$(($key, $value)),+]
    };
}

fn index_with(files: &[(&str, &str)]) -> SymbolIndex {
    let mut index = ael_langs::builtins().new_index();
    for &(path, src) in files {
        index.insert(path, src);
    }
    index
}

fn resolved_imports(index: &SymbolIndex, file: &str) -> Vec<Vec<String>> {
    index
        .file_imports(file)
        .map(|imp| index.resolve_import_targets(imp))
        .collect()
}

fn assert_external(index: &SymbolIndex, span: &SymbolSpan, specifier: &str) {
    let resolution = index.resolve_import(span);
    assert!(resolution.files.is_empty(), "{span:?}");
    assert_eq!(resolution.external.len(), 1, "{span:?}");
    let import = &resolution.external[0].import;
    assert_eq!(import.specifier(), specifier);
    assert!(import.matches_declared(&span.qualified));
}

fn canonicals(spans: &[&SymbolSpan]) -> Vec<String> {
    let mut out: Vec<String> = spans
        .iter()
        .map(|s| s.canonical_name().into_owned())
        .collect();
    out.sort();
    out
}

fn words(spec: &str) -> Vec<String> {
    spec.split_whitespace().map(str::to_string).collect()
}

fn import_spec(spec: &str) -> Vec<Vec<String>> {
    spec.split('|').map(words).collect()
}

fn assert_imports(index: &SymbolIndex, file: &str, spec: &str) {
    assert_eq!(resolved_imports(index, file), import_spec(spec), "{file}");
}

fn fixture_repo(files: &[(&str, &str)]) -> TestRepo {
    let repo = TestRepo::non_git();
    for (path, source) in files {
        repo.write(path, source);
    }
    repo
}

#[test]
fn verification_index_and_scoped_labels_work_across_ignored_paths() {
    let dir = TestRepo::non_git();
    dir.write(
        "src/engine.c",
        "// @ael-label engine_bounds\nint engine_run(void) { return 0; }\n",
    )
    .write(
        "src/other.rs",
        "// @ael-label engine_bounds\npub fn other() {}\n",
    )
    .write("tests/test_engine.c", "void test_smoke(void) {}\n")
    .write("tests/spec.rs", "#[test]\nfn rust_smoke() {}\n");

    let index = ael_langs::builtins().build_index(dir.root(), &[]);
    for (file, name) in [
        (Some("tests/test_engine.c"), "test_smoke"),
        (None, "tests::spec::rust_smoke"),
    ] {
        assert_eq!(index.resolve_verification_target_in(file, name).len(), 1);
    }
    assert!(index.has_source() && index.labels().len() == 2);

    let scoped = BTreeSet::from(["src/engine.c".to_string()]);
    let matches = index.resolve_label(&scoped, "engine_bounds");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].file.as_str(), "src/engine.c");

    // `resolve_label` matches tags literally without splitting on `#`, and `@ael-label` allows `#`.
    assert!(
        index
            .resolve_label(&scoped, "src/other.rs#engine_bounds")
            .is_empty()
    );

    let issue_index = index_with(&[(
        "src/issue.rs",
        "// @ael-label issue#123\npub fn handle_issue() {}\n",
    )]);
    let issue_scoped = BTreeSet::from(["src/issue.rs".to_string()]);
    let issue_matches = issue_index.resolve_label(&issue_scoped, "issue#123");
    assert_eq!(issue_matches.len(), 1);
    assert_eq!(
        (
            issue_matches[0].tag.as_str(),
            issue_matches[0].file.as_str()
        ),
        ("issue#123", "src/issue.rs")
    );
    assert_eq!(
        issue_index
            .resolve_label(&BTreeSet::new(), "issue#123")
            .len(),
        1
    );
}

#[test]
fn language_import_resolution_precedence_and_disambiguation() {
    // An exact file wins over a directory index, with a .tsx index as fallback.
    let index = index_with(&[
        ("src/client/app.ts", "import '../api';\nimport '../api2';"),
        ("src/api.ts", ""),
        ("src/api/index.ts", ""),
        ("src/api2/index.tsx", ""),
    ]);
    assert_imports(
        &index,
        "src/client/app.ts",
        "src/api.ts | src/api2/index.tsx",
    );

    // A sibling wins over ambiguous suffixes. System headers stay external.
    let index = index_with(&[
        (
            "a/helper.h",
            fixture_str!(
                "ast_suite/language_import_resolution_precedence_and_disambiguation/sibling/a/helper.h"
            ),
        ),
        (
            "z/helper.h",
            fixture_str!(
                "ast_suite/language_import_resolution_precedence_and_disambiguation/sibling/z/helper.h"
            ),
        ),
        (
            "include/unique.h",
            fixture_str!(
                "ast_suite/language_import_resolution_precedence_and_disambiguation/sibling/include/unique.h"
            ),
        ),
        (
            "z/work.c",
            fixture_str!(
                "ast_suite/language_import_resolution_precedence_and_disambiguation/sibling/z/work.c"
            ),
        ),
        (
            "x/work.c",
            fixture_str!(
                "ast_suite/language_import_resolution_precedence_and_disambiguation/sibling/x/work.c"
            ),
        ),
    ]);
    assert_imports(&index, "z/work.c", "z/helper.h");
    assert_imports(&index, "x/work.c", "| include/unique.h |");
    assert_external(
        &index,
        index.file_imports("x/work.c").nth(2).unwrap(),
        "stdint.h",
    );

    // A package wins over a module, but two matching roots are ambiguous.
    let index = index_with(&[
        ("pkg.py", ""),
        ("pkg/__init__.py", ""),
        ("app/call.py", "import pkg"),
        ("r1/shared/__init__.py", ""),
        ("r2/shared/__init__.py", ""),
        ("consumer/main.py", "import shared"),
    ]);
    assert_imports(&index, "app/call.py", "pkg/__init__.py");
    assert_imports(&index, "consumer/main.py", "");

    // Crate, self and parent paths resolve locally. The standard library stays external.
    let index = index_with(&[
        ("src/lib.rs", ""),
        ("src/b.rs", ""),
        ("src/a/mod.rs", "use self::sub::Thing;"),
        (
            "src/a/sub.rs",
            "use crate::b::Item;\nuse super::super::b::Item;\nuse std::collections::BTreeMap;",
        ),
    ]);
    assert_imports(&index, "src/a/sub.rs", "src/b.rs | src/b.rs |");
    assert_imports(&index, "src/a/mod.rs", "src/a/sub.rs");

    // `use crate::ROOT_LIMIT` resolves to the defining file and to scoped Const anchors.
    let rs_index = index_with(&[
        ("src/lib.rs", "pub const ROOT_LIMIT: usize = 10;\n"),
        ("src/worker.rs", "use crate::ROOT_LIMIT;\npub fn run() {}\n"),
    ]);
    assert_imports(&rs_index, "src/worker.rs", "src/lib.rs");
    let owned = BTreeSet::from(["src/lib.rs".to_string()]);
    assert_eq!(rs_index.resolve_scoped(&owned, "ROOT_LIMIT").len(), 1);
    assert_eq!(
        rs_index
            .resolve_scoped(&owned, "src/lib.rs#ROOT_LIMIT")
            .len(),
        1
    );
}

#[test]
fn anchor_suffix_and_dot_alias_matrix() {
    for (anchor, file, name) in [
        ("a/api.ts#R.dispatch", "a/api.ts", "R.dispatch"),
        ("./a/t.py#test_login", "a/t.py", "test_login"),
    ] {
        assert_eq!(
            AnchorTarget::parse(anchor),
            AnchorTarget::FileScoped { file, name }
        );
    }
    let files = pairs![
        "app/auth.py" => fixture_str!("ast_suite/anchor_suffix_and_dot_alias_matrix/app/auth.py"),
        "internal/pkg.go" => fixture_str!("ast_suite/anchor_suffix_and_dot_alias_matrix/internal/pkg.go"),
        "src/api.ts" => fixture_str!("ast_suite/anchor_suffix_and_dot_alias_matrix/src/api.ts"),
        "src/c_mod.c" => fixture_str!("ast_suite/anchor_suffix_and_dot_alias_matrix/src/c_mod.c"),
        "src/crate_mod.rs" => fixture_str!("ast_suite/anchor_suffix_and_dot_alias_matrix/src/crate_mod.rs"),
        "src/storage/pager.rs" => fixture_str!("ast_suite/anchor_suffix_and_dot_alias_matrix/src/storage/pager.rs"),
        "src/storage/wal.rs" => fixture_str!("ast_suite/anchor_suffix_and_dot_alias_matrix/src/storage/wal.rs"),
        "tests/test_auth.py" => fixture_str!("ast_suite/anchor_suffix_and_dot_alias_matrix/tests/test_auth.py"),
    ];
    let i = index_with(files);
    let owned = files.map(|(file, _)| file.to_owned()).into();
    let pager = "crate::storage::pager::flush";
    let wal = "crate::storage::wal::flush";
    let append = "crate::storage::wal::Wal::append";
    let dispatch = "src::api::Router::dispatch";
    let handle = "app::auth::Service::handle";
    let aliases = pairs![
        "flush" => "crate::storage::pager::flush crate::storage::wal::flush",
        "pager::flush" => pager,
        "wal::flush" => wal,
        "Wal::append wal::Wal::append" => append,
        "Server.Serve" => "internal::pkg::Server::Serve",
        "pkg.Handle pkg::Handle" => "internal::pkg::Handle",
        "Server.Handle internal/pkg.go#Server.Handle" => "internal::pkg::Server::Handle",
        "auth.Service.verify auth::Service::verify app/auth.py#Service.verify" => "app::auth::Service::verify",
        "api.Router.dispatch api::Router::dispatch ./src/api.ts#Router.dispatch" => dispatch,
        "crate_mod::foo" => "crate::crate_mod::foo",
        "c_mod::c_func" => "src::c_mod::c_func",
        "Service::handle" => "app::auth::Service::handle crate::crate_mod::Service::handle",
        "Service.handle" => handle,
        "append flush_page crate_mod.foo src/crate_mod.rs#crate_mod.foo c_mod.c_func" => "",
        "al::flush kg.Handle pkg..Handle pkg.Handle." => "",
    ];
    for &(aliases, canonical) in aliases {
        let want = words(canonical);
        for name in aliases.split_whitespace() {
            assert_eq!(canonicals(&i.resolve_scoped(&owned, name)), want, "{name}");
            if !name.contains('#') {
                let hits = i.resolve(name).collect::<Vec<_>>();
                assert_eq!(canonicals(&hits), want, "{name}");
                let empty = i.resolve_scoped(&BTreeSet::new(), name);
                assert_eq!(canonicals(&empty), want, "{name}");
            }
        }
    }
    for (file, name, want) in [
        ("src/api.ts", "Router.dispatch", dispatch),
        ("src/crate_mod.rs", "Service.handle", ""),
    ] {
        assert_eq!(
            canonicals(&i.resolve_scoped_in(&owned, Some(file), name)),
            words(want)
        );
    }
    assert_eq!(
        canonicals(&i.resolve_verification_target_in(None, "tests.test_auth.test_helper")),
        words("tests::test_auth::test_helper")
    );
    // Methods never expose the bare method name as a suffix.
    for (alias, canonical, shortest) in [
        ("pager::flush", pager, "flush"),
        ("wal::Wal::append", append, "Wal::append"),
        ("api.Router.dispatch", dispatch, "Router::dispatch"),
    ] {
        let mut suffixes = vec![canonical];
        while suffixes.last() != Some(&shortest) {
            suffixes.push(suffixes.last().unwrap().split_once("::").unwrap().1);
        }
        suffixes.reverse();
        assert_eq!(i.resolve(alias).next().unwrap().anchor_suffixes(), suffixes);
    }
}

#[test]
fn verification_target_anchor_matrix() {
    let py = "tests/test_auth.py";
    let ts = "tests/auth.test.ts";
    let go = "pkg/server_test.go";
    let rust = "tests/test_mod.rs";
    let wal = "tests/wal.rs";
    let mut i = ael_langs::builtins().new_index();
    i.insert_test(
        py,
        "def test_login(): pass\nclass AuthTestCase:\n def test_token_expiry(self): pass",
    );
    i.insert_test(
        ts,
        "export class AuthSuite { test_rejects_expired(): void {} }",
    );
    i.insert_test(go, "package pkg\nfunc TestServerHandle() {}");
    i.insert_test(rust, "#[test]\nfn test_rs() {}");
    i.insert_test(wal, "#[test]\nfn test_wal() {}");
    let hits = pairs![
        (py,"tests::test_auth::test_login") => ("test_login","test_auth.test_login test_auth::test_login"),
        (py,"tests::test_auth::AuthTestCase::test_token_expiry") =>
            ("AuthTestCase.test_token_expiry","test_auth.AuthTestCase.test_token_expiry"),
        (ts,"tests::auth.test::AuthSuite::test_rejects_expired") =>
            ("AuthSuite.test_rejects_expired","auth.test.AuthSuite.test_rejects_expired auth.test::AuthSuite::test_rejects_expired"),
        (go,"pkg::server_test::TestServerHandle") => ("","pkg.server_test.TestServerHandle"),
        (rust,"tests::test_mod::test_rs") => ("","test_mod::test_rs"),
        (wal,"tests::wal::test_wal") => ("","wal::test_wal"),
    ];
    for &((file, canonical), (local, aliases)) in hits {
        for (scope, names) in [(Some(file), local), (None, aliases)] {
            for name in names.split_whitespace() {
                let hits = i.resolve_verification_target_in(scope, name);
                assert_eq!(hits.len(), 1, "{name}");
                assert_eq!(hits[0].file.as_str(), file);
                assert_eq!(hits[0].canonical_name(), canonical);
            }
        }
    }
    for (scope, name) in [
        (None, "test.AuthSuite.test_rejects_expired"),
        (None, "test_mod.test_rs"),
        (Some(rust), "test_mod.test_rs"),
        (None, "al::test_wal"),
    ] {
        assert!(i.resolve_verification_target_in(scope, name).is_empty());
    }
}

fn assert_same_index(live: &SymbolIndex, cold: &SymbolIndex) {
    assert!(live.parsed_files().eq(cold.parsed_files()));
    assert_eq!(live.indexed_languages(), cold.indexed_languages());
    assert_eq!(live.spans(), cold.spans());
    assert_eq!(live.verification_spans(), cold.verification_spans());
    assert_eq!(live.labels(), cold.labels());
    assert!(live.same_model_state(cold));
    for file in cold.parsed_files() {
        assert_eq!(live.file(file), cold.file(file));
        assert_eq!(live.file_labels(file), cold.file_labels(file));
        let got = resolved_imports(live, file);
        assert_eq!(got, resolved_imports(cold, file), "{file}");
    }
    for span in cold.spans().iter().filter(|span| !span.is_import()) {
        assert!(live.resolve(&span.name).eq(cold.resolve(&span.name)));
    }
    for span in cold.verification_spans() {
        let live_hits = live.resolve_verification_target_in(None, &span.name);
        let cold_hits = cold.resolve_verification_target_in(None, &span.name);
        assert_eq!(live_hits, cold_hits);
    }
}

#[test]
fn replacing_and_removing_sources_preserves_cold_index_and_barrel_routing() {
    let ignore = ["web/gateway.mjs".to_string()];
    let gateway = "web/gateway.mjs";
    let rust_root = "src/lib.rs";
    let repo = fixture_repo(pairs![
        "web/gateway.mjs" => "export * from './private.mjs';",
        "web/caller.mjs" => "import { secret } from './gateway.mjs';",
        "web/private.mjs" => "export function secret() { return 1 }",
        "web/empty.js" => "void 0;",
        "web/package.json" => r#"{"type":"commonjs"}"#,
        "go.mod" => "module example.com/b",
        "go/main.go" => "package main\nimport \"example.com/b/p\"",
        "p/api.go" => "package p\nfunc Open() {}",
        rust_root => "pub mod caller; pub mod private; pub use private::S;",
        "src/caller.rs" => "use crate::S;",
        "src/private.rs" => "pub struct S;\n// @ael-label payload\npub fn foo() {}",
    ]);
    let mut live = ael_langs::builtins().build_index(repo.root(), &ignore);
    let cold = || ael_langs::builtins().build_index(repo.root(), &ignore);
    assert_same_index(&live, &cold());
    for (path, replacement) in [
        ("web/package.json", r#"{"type":"module"}"#),
        ("go.mod", "module example.com/renamed"),
        (
            gateway,
            "export const secret = 0;\nexport function gatewayCheck() {}",
        ),
        (
            rust_root,
            "pub mod caller; pub mod private; pub use private::Other;",
        ),
        ("src/private.rs", "pub struct Other;\npub fn bar() {}"),
        ("src/a.rs", "pub fn bar() {}"),
    ] {
        repo.write(path, replacement);
        live.replace_file(path, replacement);
        assert_same_index(&live, &cold());
    }
    let removals = "src/a.rs src/private.rs web/private.mjs web/gateway.mjs web/package.json
        go.mod go/main.go p/api.go src/lib.rs src/caller.rs";
    for path in removals.split_whitespace() {
        repo.remove(path);
        live.remove_file(path);
        assert_same_index(&live, &cold());
    }
}
