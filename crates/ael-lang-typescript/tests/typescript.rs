use std::sync::LazyLock;

use ael_ast::{ImportMention, Registry, RegistryBuilder, SymbolIndex, TypeOnlyOrigin};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_typescript::register(&mut b);
    b.build()
});

macro_rules! index_with {
    ($($file:expr => $body:expr),+ $(,)?) => {{
        let mut index = SymbolIndex::new(&REGISTRY);
        $(index.insert($file, $body);)+
        index
    }};
}

#[test]
fn unresolved_probes() {
    let before = index_with![
        "caller.ts" => "import './untracked';",
        "other.ts" => "import './present';",
        "present.ts" => "export const x=1;",
    ];
    let mut i = before.clone();
    assert_eq!(
        i.routing_affected(&before, &["README.md".into()]),
        ["caller.ts"].into()
    );
    i.insert_verification_only("untracked.ts", "export const x=1;");
    assert_eq!(i.routing_affected(&before, &[]), ["caller.ts"].into());
    i.replace_file("caller.ts", "import './present';");
    assert!(
        i.routing_affected(&before, &["caller.ts".into()])
            .is_empty()
    );
}

#[test]
fn typescript_workspace_barrels_type_only_and_vitest_blocks() {
    let mut index = index_with![
        "package.json" => r#"{"workspaces":["packages/*"]}"#,
        "packages/core/package.json" => r#"{"name":"@acme/core","exports":{".":"./src/index.ts"}}"#,
        "packages/core/src/ledger.ts" => "export interface Entry { cents: number }\nexport function post(e: Entry): number { return e.cents; }",
        "packages/core/src/index.ts" => "export { post, type Entry } from './ledger';",
        "packages/app/src/main.ts" => "import { post, type Entry } from '@acme/core';\nimport type { Entry as PureEntry } from '@acme/core';\nimport { missing } from 'react';",
    ];
    index.insert_verification_only(
        "packages/core/src/ledger.test.ts",
        "describe('ledger', () => { it('posts entries', () => {}); });",
    );

    let imports: Vec<_> = index.file_imports("packages/app/src/main.ts").collect();
    assert_eq!(imports.len(), 3);
    let local = index.resolve_import(imports[0]);
    assert_eq!(local.files.len(), 1);
    assert_eq!(local.files[0].file, "packages/core/src/ledger.ts");
    assert_eq!(
        imports[0].import_mentions("post"),
        ImportMention {
            matches: true,
            precise: true
        }
    );
    assert_eq!(
        index.import_type_only_origin(imports[0]),
        TypeOnlyOrigin::Ordinary
    );
    assert_eq!(
        index.import_type_only_origin(imports[1]),
        TypeOnlyOrigin::ExplicitTypeDeclaration
    );

    let ext = index.resolve_import(imports[2]);
    assert_eq!(ext.external[0].import.specifier(), "react");

    let test_sym = index
        .verification_spans()
        .iter()
        .find(|s| s.is_test())
        .unwrap();
    assert_eq!(test_sym.qualified, "ledger::posts_entries");
}
