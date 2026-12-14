use ael_ast::extract_symbols;
use std::path::Path;

#[test]
fn typescript_helpers_are_not_registered_tests() {
    let path = "tests/test-utils.ts";
    let source = "export function replacer() {}\nexport const test_helper = () => {};\nit('works', () => {});";
    let spans = extract_symbols(Path::new(path), source);
    assert_eq!(spans.iter().filter(|s| s.is_test()).count(), 1);
}

#[test]
fn rust_glob_distinguishes_variants_from_references() {
    let mut index = ael_ast::SymbolIndex::default();
    index.insert(
        "src/lib.rs",
        "mod shell; mod dry_run; mod keyword; pub use shell::Shell; pub use dry_run::DryRun;",
    );
    index.insert("src/shell.rs", "pub struct Shell;");
    index.insert("src/dry_run.rs", "pub struct DryRun;");
    index.insert(
        "src/keyword.rs",
        "use super::*; enum Keyword { Shell, Run(DryRun) }",
    );
    let targets: Vec<_> = index
        .file_imports("src/keyword.rs")
        .flat_map(|i| index.resolve_import_targets(i))
        .collect();
    assert!(targets.iter().any(|t| t == "src/dry_run.rs"), "{targets:?}");
    assert!(!targets.iter().any(|t| t == "src/shell.rs"), "{targets:?}");
}

#[test]
fn typescript_callable_exports_keep_wrapped_implementations() {
    let source = r#"
const impl = () => 1;
export const cast = impl as unknown as T;
export const checked = impl satisfies T;
export const grouped = (() => 2);
export const wrapped = wrap(impl);
export const inline = memo((x: number) => x);
export const data = (1 as number);
export const items = xs.map(x => x);
export const plain = () => 0;
"#;
    let spans = extract_symbols(Path::new("src/store.ts"), source);
    let functions: Vec<_> = spans
        .iter()
        .filter(|s| s.is_public_declaration() && s.kind().is_callable())
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(
        functions,
        ["cast", "checked", "grouped", "wrapped", "inline", "plain"]
    );
}
