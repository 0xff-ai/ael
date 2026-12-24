use ael_ast::core::{ImportFlags, RegistryBuilder};
use ael_ast::resolve::LookupMode;
use ael_ast::{Registry, SymbolIndex};
use std::sync::LazyLock;

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut builder = RegistryBuilder::new();
    ael_lang_typescript::register(&mut builder);
    builder.build()
});

fn index_with(source: &str) -> SymbolIndex {
    let mut index = SymbolIndex::new(&REGISTRY);
    index.insert("app.ts", source);
    index.insert(
        "target.ts",
        "export type Secret = string; export const value = 1;",
    );
    index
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
