use ael_ast::TypeOnlyOrigin::*;
use rstest::rstest;

#[rstest]
#[case("from typing import TYPE_CHECKING", "TYPE_CHECKING", true)]
#[case("from typing_extensions import TYPE_CHECKING as TC", "TC", true)]
#[case("import typing as t", "t.TYPE_CHECKING", true)]
#[case("import typing_extensions", "typing_extensions.TYPE_CHECKING", true)]
#[case("", "TYPE_CHECKING", false)]
#[case("import config", "config.TYPE_CHECKING", false)]
#[case("import typing; typing = fake", "typing.TYPE_CHECKING", false)]
#[case("import typing as t; t = fake", "t.TYPE_CHECKING", false)]
#[case("from typing import TYPE_CHECKING", "not TYPE_CHECKING", false)]
fn guard(#[case] setup: &str, #[case] condition: &str, #[case] proven: bool) {
    let src = format!("{setup}\nif {condition}: import guarded\nelse: import runtime");
    check(
        &src,
        &[if proven { ProvenTypingGuard } else { Ordinary }, Ordinary],
    );
}

fn check(src: &str, expected: &[ael_ast::TypeOnlyOrigin]) {
    let i = index_with!["a.py" => src];
    let lines: Vec<_> = src.lines().collect();
    let imports = i
        .file_imports("a.py")
        .filter(|s| lines[s.start_line() - 1].contains(": import"));
    let origins = imports.map(|s| i.import_type_only_origin(s));
    assert_eq!(origins.collect::<Vec<_>>(), expected, "{src}");
}

#[test]
fn shadowing() {
    for shadow in [
        "TC = True",
        "def TC(): pass",
        "class TC: pass",
        "from other import TC",
        "import other as TC",
        "for TC in xs: pass",
        "with x as TC: pass",
        "TC, x = pair",
    ] {
        let src = format!(
            "from typing import TYPE_CHECKING as TC\nif TC: import a\n{shadow}\nif TC: import b"
        );
        check(&src, &[ProvenTypingGuard, Ordinary]);
    }
    check(
        "from typing import TYPE_CHECKING as TC\ndef f(TC):\n if TC: import a\ndef g():\n if TC: import b\n TC=True\nclass C:\n TC=True\n if TC: import c\n def method(self):\n  if TC: import d\nif TC: import e",
        &[
            Ordinary,
            Ordinary,
            Ordinary,
            ProvenTypingGuard,
            ProvenTypingGuard,
        ],
    );
    for src in [
        "import typing as t\nt.TYPE_CHECKING=True\nif t.TYPE_CHECKING: import a",
        "from typing import TYPE_CHECKING as TC\ndef f():\n if TC: import a\nTC=True",
        "import typing as t\ndef f():\n if t.TYPE_CHECKING: import a\nt=fake",
    ] {
        check(src, &[Ordinary]);
    }
}

#[rstest]
#[case("for _ in range(2):\n if TC:\n  import subprocess\n TC=True")]
#[case("while running:\n if TC: import subprocess\n del TC")]
#[case("while running:\n if TC: import subprocess\n if (TC := True): pass")]
#[case("while running:\n for _ in items:\n  if TC: import subprocess\n TC+=1")]
#[case("while running:\n if TC: import subprocess\n for TC in items: pass")]
fn loop_rebinds(#[case] body: &str) {
    let i = index_with![
        "a.py" => &format!("from typing import TYPE_CHECKING as TC\n{body}"),
    ];
    let s = i.file_imports("a.py").nth(1).unwrap();
    assert_eq!(i.import_type_only_origin(s), Ordinary);
    assert!(!i.resolve_import(s).external.is_empty());
}

#[test]
fn selected_bindings_through_cycles() {
    let mut i = index_with![
        "package.json" => r#"{"workspaces":["packages/*"]}"#,
        "packages/pkg/package.json" => r#"{"name":"pkg","exports":{".":{"types":"./types.d.ts","default":"./runtime.js"}}}"#,
    ];
    let types = "packages/pkg/types.d.ts";
    let js = "packages/pkg/runtime.js";
    i.insert(types, "export declare class T {}");
    i.insert(js, "export class T {}");
    i.insert(
        "leaf.ts",
        "export interface I {} export type A=string; export const V=1;",
    );
    i.insert_verification_only("a.ts", "export * from './b';");
    i.insert_verification_only(
        "b.ts",
        "export * from './a'; export type { V as X, I, A } from './leaf';",
    );
    i.insert(
        "app.ts",
        "import type {T} from 'pkg'; import {T as Runtime} from 'pkg';
import type {X} from './a'; import {X as Value} from './a'; import type {I,A} from './a';
import type {I,V} from './leaf'; import type {Missing} from './missing';",
    );
    for _ in 0..2 {
        let mut spans = i.file_imports("app.ts");
        for (origin, file) in [
            (ExplicitTypeDeclaration, types),
            (Ordinary, js),
            (Ordinary, "leaf.ts"),
            (Ordinary, "leaf.ts"),
            (ExplicitTypeDeclaration, "leaf.ts"),
            (Ordinary, "leaf.ts"),
            (Ordinary, ""),
        ] {
            let s = spans.next().unwrap();
            assert_eq!(i.import_type_only_origin(s), origin);
            assert_eq!(i.resolve_import_targets(s).join(","), file);
        }
        assert!(spans.next().is_none());
    }
    let external = index_with![
        "x.ts" => "import type {A} from 'pkg'; import {type B} from 'pkg';",
    ];
    let origins = external
        .file_imports("x.ts")
        .map(|s| external.import_type_only_origin(s));
    assert!(origins.eq([ExplicitTypeDeclaration, Ordinary]));
}
