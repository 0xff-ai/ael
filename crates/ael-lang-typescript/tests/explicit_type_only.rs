use ael_ast::core::ImportFlags;
use ael_ast::resolve::LookupMode;
use ael_ast::{Registry, test_support::TestIndex};
use std::sync::LazyLock;

static REGISTRY: LazyLock<Registry> =
    LazyLock::new(|| Registry::from_pack(ael_lang_typescript::register));

fn index_with(source: &str) -> TestIndex {
    REGISTRY.test_index(&[
        ("app.ts", source),
        (
            "target.ts",
            "export type Secret = string; export const value = 1;",
        ),
    ])
}

#[test]
fn explicit_star_type_reexports_are_classified() {
    for source in [
        "export type * from './target';",
        "export type * as Types from './target';",
        "export /* why */ type /* boundary */ * from './target';",
    ] {
        let index = index_with(source);
        let span = index.file_imports("app.ts").next().unwrap();
        let import = span.import_ref().unwrap();
        assert!(
            import.flags.contains(ImportFlags::EXPLICIT_TYPE_DECL),
            "{span:?}"
        );
        assert_eq!(import.mode, LookupMode::Type, "{span:?}");
    }
}

#[test]
fn explicit_declarations_remain_distinct_from_inline_types_and_dynamic_imports() {
    for (source, mode, explicit) in [
        (
            "import type {Secret} from './target';",
            LookupMode::Type,
            true,
        ),
        (
            "export type {Secret} from './target';",
            LookupMode::Type,
            true,
        ),
        (
            "import {type Secret} from './target';",
            LookupMode::Type,
            false,
        ),
        (
            "export {type Secret} from './target';",
            LookupMode::Type,
            false,
        ),
        ("import {value} from './target';", LookupMode::Value, false),
        (
            "const pending = import('./target');",
            LookupMode::Value,
            false,
        ),
    ] {
        let index = index_with(source);
        let span = index.file_imports("app.ts").next().unwrap();
        let import = span.import_ref().unwrap();
        assert_eq!(
            import.flags.contains(ImportFlags::EXPLICIT_TYPE_DECL),
            explicit,
            "{span:?}"
        );
        assert_eq!(import.mode, mode, "{span:?}");
    }
}

/// Erasure is a property of the syntax: a class target does not make `import type` a runtime import.
#[test]
fn erasure_does_not_depend_on_the_target_declaration() {
    for (source, erased) in [
        ("import type { Secret } from './target';", true),
        ("import type { value } from './target';", true),
        ("import type * as all from './target';", true),
        ("import type Legacy = require('./target');", true),
        ("export type { value } from './target';", true),
        ("export type * from './target';", true),
        ("type Q = typeof import('./target');", true),
        ("type I = import('./target').Secret;", true),
        ("import { type Secret } from './target';", false),
        ("export { type Secret } from './target';", false),
        ("import { value } from './target';", false),
        ("import Legacy = require('./target');", false),
        ("import './target';", false),
        ("const kind = typeof import('./target');", false),
    ] {
        let index = index_with(source);
        let span = index.file_imports("app.ts").next().unwrap();
        assert_eq!(span.is_erased_import(), erased, "{source}");
    }
}

#[test]
fn type_import_require_sets_type_mode_omits_external_and_does_not_shadow_require() {
    let index = REGISTRY.test_index(&[(
        "app.ts",
        "import type Legacy = require('forbidden-pkg');\n\
         import Runtime = require('forbidden-pkg');\n\
         import type require = require('type-only-require');\n\
         const dyn = require('real-pkg');\n",
    )]);
    let spans: Vec<_> = index.file_imports("app.ts").collect();
    assert_eq!(spans.len(), 4);

    for (span, mode, erased, ext) in [
        (spans[0], LookupMode::Type, true, &[][..]),
        (spans[1], LookupMode::Value, false, &["forbidden-pkg"][..]),
        (spans[2], LookupMode::Type, true, &[][..]),
        (spans[3], LookupMode::Value, false, &["real-pkg"][..]),
    ] {
        let imp = span.import_ref().unwrap();
        assert_eq!((imp.mode, span.is_erased_import()), (mode, erased));
        assert_eq!(imp.flags.contains(ImportFlags::EXPLICIT_TYPE_DECL), erased);
        let res = index.resolve_import(span);
        let got_ext: Vec<_> = res.external.iter().map(|e| e.import.specifier()).collect();
        assert_eq!((res.files.is_empty(), got_ext.as_slice()), (true, ext));
    }
}

#[test]
fn inline_type_import_never_resolves_barrel_reexport_origins_as_runtime_targets() {
    let index = REGISTRY.test_index(&[
        (
            "private/api.ts",
            "export type Foo = string; export const value = 1;",
        ),
        ("allowed/api.ts", "export const safe = 1;"),
        (
            "export_type_barrel/index.ts",
            "export type { Foo } from '../private/api';\n\
             export type { Stats } from 'forbidden-pkg';\n\
             export { safe } from '../allowed/api';\n",
        ),
        (
            "export_barrel/index.ts",
            "export { Foo } from '../private/api';\n\
             export { safe } from '../allowed/api';\n",
        ),
        (
            "star_barrel/index.ts",
            "export * from '../private/api';\n\
             export { safe } from '../allowed/api';\n",
        ),
        (
            "local_type_barrel/index.ts",
            "import { Foo } from '../private/api';\n\
             export { type Foo };\n\
             export { safe } from '../allowed/api';\n",
        ),
        (
            "star_type_barrel/index.ts",
            "export type * from '../private/api';\n\
             export { safe } from '../allowed/api';\n",
        ),
        (
            "app/main.ts",
            "import { type Foo } from '../export_type_barrel';\n\
             import { type Stats } from '../export_type_barrel';\n\
             import { type Foo as F1, safe } from '../export_type_barrel';\n\
             import { type Foo as F2 } from '../export_barrel';\n\
             import { type Foo as F3, safe as s3 } from '../export_barrel';\n\
             import { type Foo as F4 } from '../star_barrel';\n\
             import { type Foo as F5, safe as s5 } from '../star_barrel';\n\
             import { type Foo as F6 } from '../local_type_barrel';\n\
             import { type Foo as F7, safe as s7 } from '../local_type_barrel';\n\
             import { type Foo as F8 } from '../star_type_barrel';\n",
        ),
    ]);
    let spans: Vec<_> = index.file_imports("app/main.ts").collect();
    let expected: &[&[&str]] = &[
        &["export_type_barrel/index.ts"],
        &["export_type_barrel/index.ts"],
        &["allowed/api.ts"],
        &["export_barrel/index.ts"],
        &["allowed/api.ts"],
        &["star_barrel/index.ts"],
        &["allowed/api.ts"],
        &["local_type_barrel/index.ts"],
        &["allowed/api.ts"],
        &["star_type_barrel/index.ts"],
    ];
    assert_eq!(spans.len(), expected.len());
    for (span, want_files) in spans.into_iter().zip(expected) {
        let res = index.resolve_import(span);
        assert!(res.external.is_empty(), "{res:?}");
        let mut got: Vec<_> = res.files.iter().map(|t| t.file.as_str()).collect();
        got.sort_unstable();
        assert_eq!(got.as_slice(), *want_files, "{span:?} -> {res:?}");
    }
}
