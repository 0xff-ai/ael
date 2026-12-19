use ael_ast::resolve::ResolutionIssue;
use ael_langs::SymbolIndex;
use rstest::rstest;
const IMPORT: &str = "import 'local-lib';";
#[rstest]
#[case(
    "go.work",
    "use (",
    "app/main.go",
    "package main\nimport \"example.org/lib\""
)]
#[case("app/package.json", "{", "app/main.ts", IMPORT)]
#[case("package.json", "{", "app/main.ts", IMPORT)]
#[case("packages/broken/package.json", "{", "app/main.ts", IMPORT)]
fn rejected_metadata_blocks_external_fallback(
    #[case] manifest: &str,
    #[case] body: &str,
    #[case] file: &str,
    #[case] source: &str,
) {
    let mut index = index_with![
        "app/go.mod" => "module example.org/app",
        "package.json" => r#"{"workspaces":["packages/*"]}"#,
        "app/package.json" => "{}",
        manifest => body,
        file => source,
    ];
    let outcome = index.resolve_import_outcome(index.file_imports(file).next().unwrap());
    assert!(outcome.resolution.external.is_empty(), "{manifest}");
    assert!(matches!(
        outcome.issues.as_slice(),
        [ResolutionIssue::Unresolved { .. }]
    ));
    index.remove_file(manifest);
    assert_eq!(
        index
            .resolve_import(index.file_imports(file).next().unwrap())
            .external
            .len(),
        1
    );
}
#[test]
fn rejected_cargo_package_does_not_inherit_the_outer_packages_alias() {
    let mut index = index_with![
        "Cargo.toml" => "[package]\nname='outer'\n[dependencies]\nwire={package='api',path='api'}",
        "api/Cargo.toml" => "[package]\nname='api'",
        "api/src/lib.rs" => "pub struct Token;",
        "nested/src/lib.rs" => "use wire::Token;",
    ];
    let routes = |index: &SymbolIndex| {
        let span = index.file_imports("nested/src/lib.rs").next().unwrap();
        index.resolve_import_targets(span)
    };
    assert_eq!(routes(&index), ["api/src/lib.rs"]);
    index.insert("nested/Cargo.toml", "[package");
    assert!(routes(&index).is_empty());
    let span = index.file_imports("nested/src/lib.rs").next().unwrap();
    let outcome = index.resolve_import_outcome(span);
    assert!(outcome.resolution.external.is_empty());
    assert!(matches!(
        outcome.issues.as_slice(),
        [ResolutionIssue::Unresolved { .. }]
    ));
}

#[test]
fn rejected_npm_metadata_preserves_local_barrel_edges() {
    let mut index = index_with!["app.ts" => "import { local, remote } from './gateway';"];
    index.insert_verification_only(
        "gateway.ts",
        "export { local } from './secret'; export { remote } from 'pkg';",
    );
    index.insert("secret.ts", "export const local = 1;");
    index.insert("package.json", "{");
    let span = index.file_imports("app.ts").next().unwrap();
    let outcome = index.resolve_import_outcome(span);
    assert_eq!(index.resolve_import_targets(span), ["secret.ts"]);
    assert!(outcome.resolution.external.is_empty());
    assert!(matches!(
        outcome.issues.as_slice(),
        [ResolutionIssue::Unresolved { .. }]
    ));
}
