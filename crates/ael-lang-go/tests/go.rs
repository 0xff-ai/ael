use std::sync::LazyLock;

use ael_ast::{Registry, RegistryBuilder, SymbolIndex, SymbolKind};

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    let mut b = RegistryBuilder::new();
    ael_lang_go::register(&mut b);
    b.build()
});

#[test]
fn go_workspace_imports_methods_and_tests() {
    let mut index = SymbolIndex::new(&REGISTRY);
    index.insert(
        "go.work",
        "go 1.22\nuse (\n\t./cmd/api\n\t./pkg/ledger\n)\n",
    );
    index.insert("pkg/ledger/go.mod", "module example.com/ledger\ngo 1.22\n");
    index.insert(
        "pkg/ledger/ledger.go",
        r#"package ledger

type Account struct {
	Balance int
}

func (a *Account) Credit(amount int) int {
	// @ael-label credit
	a.Balance += amount
	return a.Balance
}
"#,
    );
    index.insert(
        "cmd/api/go.mod",
        "module example.com/api\ngo 1.22\nrequire example.com/ledger v0.0.0\n",
    );
    index.insert(
        "cmd/api/main.go",
        r#"package main

import (
	"example.com/ledger"
	"github.com/google/uuid"
)

func main() {}
"#,
    );
    index.insert_verification_only(
        "pkg/ledger/ledger_test.go",
        "package ledger\nimport \"testing\"\nfunc TestCredit(t *testing.T) {}\n",
    );

    let imports: Vec<_> = index.file_imports("cmd/api/main.go").collect();
    assert_eq!(
        index.resolve_import_targets(imports[0]),
        ["pkg/ledger/ledger.go"]
    );
    assert_eq!(
        index.resolve_import(imports[1]).external[0]
            .import
            .specifier(),
        "github.com/google/uuid"
    );

    let credit = index.resolve("Account.Credit").next().unwrap();
    assert_eq!(credit.kind(), SymbolKind::Method);
    assert!(credit.is_public());
    assert!(
        index
            .verification_spans()
            .iter()
            .any(|s| s.name == "TestCredit" && s.is_test())
    );
}
