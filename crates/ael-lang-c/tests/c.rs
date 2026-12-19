use std::path::Path;
use std::sync::LazyLock;

use ael_ast::{Registry, RegistryBuilder, SymbolIndex, SymbolKind};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_c::register(&mut b);
    b.build()
});

#[test]
fn c_headers_includes_declarations_and_labels() {
    let mut index = SymbolIndex::new(&REGISTRY);
    index.insert(
        "include/ledger.h",
        "typedef struct Account { int cents; } Account;\nint ledger_post(Account *acct, int delta);\n",
    );
    index.insert(
        "src/ledger.c",
        r#"#include "../include/ledger.h"
#include <stdint.h>

static int clamp_zero(int v) { return v < 0 ? 0 : v; }

int ledger_post(Account *acct, int delta) {
    /* @ael-label apply_delta */
    acct->cents = clamp_zero(acct->cents + delta);
    return acct->cents;
}
"#,
    );

    let imports: Vec<_> = index.file_imports("src/ledger.c").collect();
    assert_eq!(
        index.resolve_import_targets(imports[0]),
        ["include/ledger.h"]
    );
    let sys = index.resolve_import(imports[1]);
    assert_eq!(sys.external[0].import.specifier(), "stdint.h");
    assert!(sys.external[0].import.matches_declared("<stdint.h>"));

    let post = index
        .file("src/ledger.c")
        .iter()
        .find(|s| s.name == "ledger_post")
        .unwrap();
    assert_eq!(post.kind(), SymbolKind::Function);
    assert!(post.is_public());

    let helper = index
        .file("src/ledger.c")
        .iter()
        .find(|s| s.name == "clamp_zero")
        .unwrap();
    assert!(!helper.is_public());

    let labels = REGISTRY.extract_labels(
        Path::new("src/ledger.c"),
        "int f(void) { /* @ael-label apply_delta */ return 1; }",
    );
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].tag, "apply_delta");
}
