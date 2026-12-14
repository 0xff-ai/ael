use ael_ast::extract_symbols;
use std::path::Path;

#[test]
fn typescript_helpers_are_not_registered_tests() {
    let path = "tests/test-utils.ts";
    let source = "export function replacer() {}\nexport const test_helper = () => {};\nit('works', () => {});";
    let spans = extract_symbols(Path::new(path), source);
    assert_eq!(spans.iter().filter(|s| s.is_test()).count(), 1);
}
