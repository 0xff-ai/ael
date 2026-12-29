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
fn type_import_require_sets_type_mode_and_omits_external() {
    let index = REGISTRY.test_index(&[(
        "app.ts",
        "import type Legacy = require('forbidden-pkg');\n\
         import Runtime = require('forbidden-pkg');\n",
    )]);
    let spans: Vec<_> = index.file_imports("app.ts").collect();
    assert_eq!(spans.len(), 2);

    for (span, mode, erased, ext) in [
        (spans[0], LookupMode::Type, true, &[][..]),
        (spans[1], LookupMode::Value, false, &["forbidden-pkg"][..]),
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
fn inline_type_import_does_not_attribute_runtime_dep_through_erased_barrel_reexport() {
    let index = REGISTRY.test_index(&[
        (
            "private/api.ts",
            "export type Foo = string; export const value = 1;",
        ),
        ("allowed/api.ts", "export const safe = 1;"),
        (
            "barrel/index.ts",
            "export type { Foo } from '../private/api';\n\
             export type { Stats } from 'forbidden-pkg';\n\
             export { safe } from '../allowed/api';\n",
        ),
        (
            "star_barrel/index.ts",
            "export type * from '../private/api';\nexport { safe } from '../allowed/api';\n",
        ),
        (
            "inline_barrel/index.ts",
            "export { type Foo } from '../private/api';\n",
        ),
        (
            "app/main.ts",
            "import { type Foo } from '../barrel';\n\
             import { type Stats } from '../barrel';\n\
             import { type Foo as F, safe } from '../barrel';\n\
             import { type Foo as S } from '../star_barrel';\n\
             import { type Foo as I } from '../inline_barrel';\n",
        ),
    ]);
    let spans: Vec<_> = index.file_imports("app/main.ts").collect();
    assert_eq!(spans.len(), 5);
    for (span, has_private, has_allowed) in [
        (spans[0], false, false),
        (spans[1], false, false),
        (spans[2], false, true),
        (spans[3], false, false),
        (spans[4], true, false),
    ] {
        let res = index.resolve_import(span);
        assert!(res.external.is_empty(), "{res:?}");
        assert_eq!(
            res.files.iter().any(|t| t.file == "private/api.ts"),
            has_private,
            "{res:?}"
        );
        assert_eq!(
            res.files.iter().any(|t| t.file == "allowed/api.ts"),
            has_allowed,
            "{res:?}"
        );
    }
}
