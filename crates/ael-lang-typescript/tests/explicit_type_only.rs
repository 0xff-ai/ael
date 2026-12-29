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
