//! `ael contract`, dependency checks, and test links distinguish the three path roles.

use super::index_config::contracts;
use crate::{accepted_opts, fixture_repo, open_engine};
use ael_ast::resolve::Role;
use ael_engine::*;
use ael_model::{ContractNoteCode, FileKind, OwnershipOutcome, Rule};

const PRODUCTION: &str = "src/app/index.ts";
const TEST: &str = "src/app/index.test.ts";
const IRRELEVANT: &str = "src/app/vite.config.ts";
const UNOWNED: &str = "src/unowned.ts";

#[test]
fn contract_distinguishes_production_test_and_irrelevant_files() {
    let r = fixture_repo("symbol_roles");

    let mut e = open_engine(&r);
    let report = e.check(&accepted_opts()).unwrap();
    let index = e.cached_index().unwrap();
    assert_eq!(index.classify_path(PRODUCTION), Role::Production);
    assert_eq!(index.classify_path(TEST), Role::Test);
    assert_eq!(index.classify_path(IRRELEVANT), Role::Irrelevant);
    let parsed: Vec<_> = index.parsed_files().collect();
    assert!(parsed.contains(&PRODUCTION));
    assert!(parsed.contains(&UNOWNED));
    assert!(!parsed.contains(&TEST));
    assert!(!parsed.contains(&IRRELEVANT));

    let [production, test, irrelevant, unowned] =
        contracts(&mut e, [PRODUCTION, TEST, IRRELEVANT, UNOWNED]);

    assert_eq!(production.kind, FileKind::Source);
    assert_eq!(production.ownership, OwnershipOutcome::Owned);
    assert!(!production.tests.iter().any(|p| p == IRRELEVANT));
    assert_eq!(production.tests, [TEST]);

    assert_eq!(test.kind, FileKind::Test);
    assert_eq!(test.ownership, OwnershipOutcome::Test);
    assert_eq!(test.under_test, [PRODUCTION]);
    assert!(
        test.notes
            .iter()
            .any(|note| note.code == ContractNoteCode::TestsNotBoundaryChecked)
    );

    assert_eq!(irrelevant.kind, FileKind::Irrelevant);
    assert_eq!(irrelevant.ownership, OwnershipOutcome::Irrelevant);
    assert!(irrelevant.owners.is_empty());
    assert!(
        irrelevant
            .notes
            .iter()
            .any(|note| note.code == ContractNoteCode::IrrelevantFile)
    );
    assert!(
        !irrelevant
            .notes
            .iter()
            .any(|note| note.code == ContractNoteCode::SiblingComponentNotMatched)
    );
    assert!(irrelevant.tests.is_empty());
    assert!(irrelevant.under_test.is_empty());

    assert_eq!(unowned.kind, FileKind::Source);
    assert_eq!(unowned.ownership, OwnershipOutcome::UnownedWillFail);

    let unowned_files: Vec<_> = report
        .diagnostics()
        .iter()
        .filter(|d| d.rule == Rule::BindUnownedFile)
        .filter_map(|d| d.loc.as_ref().map(|loc| loc.file.display().to_string()))
        .collect();
    assert_eq!(unowned_files, [UNOWNED]);

    let scan = e
        .scan_report(&ScanOptions {
            tests: true,
            ..Default::default()
        })
        .unwrap();
    let tests = scan.tests.unwrap().items;
    assert_eq!(tests.len(), 1);
    assert_eq!(tests[0].test_file, TEST);
    assert_eq!(tests[0].imports_prod, [PRODUCTION]);
}
