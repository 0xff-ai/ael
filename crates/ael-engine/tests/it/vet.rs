use crate::{fixture_path, open_engine};
use ael_engine::{VetOptions, init_workspace_with_auto_ignores};
use ael_testkit::TestRepo;

#[test]
fn vet_handles_empty_workspace_without_k_files() {
    let repo = TestRepo::non_git();
    repo.write("src/api/handler.ts", "export function handle() {}\n")
        .write("src/db/store.ts", "export function save() {}\n");
    init_workspace_with_auto_ignores(repo.root(), Some("empty_demo"), &[], &[]).unwrap();

    let report = open_engine(&repo).vet(&VetOptions::default()).unwrap();
    assert!(report.empty_spec);
    assert_eq!(
        (
            report.component_count,
            report.unowned_files,
            report.unowned_prefixes.total
        ),
        (0, 2, 2)
    );
}

#[test]
fn vet_uses_primary_owners_for_nested_globs_cohesion_none_and_excludes_externals() {
    let repo = TestRepo::non_git();
    repo.copy_dir(fixture_path(
        "vet/vet_uses_primary_owners_for_nested_globs_cohesion_none_and_excludes_externals/sources",
    ));
    init_workspace_with_auto_ignores(repo.root(), Some("nested_demo"), &[], &[]).unwrap();
    repo.copy_dir(fixture_path(
        "vet/vet_uses_primary_owners_for_nested_globs_cohesion_none_and_excludes_externals/spec",
    ));

    let mut engine = open_engine(&repo);
    let report = engine.vet(&VetOptions::default()).unwrap();
    assert_eq!(report.multi_owned_files, 0);
    assert!(report.divergences.items.is_empty());
    assert!(
        report
            .one_way_edges
            .items
            .iter()
            .all(|e| e.to != "axios" && e.from != "axios")
    );
    let row = |id| {
        report
            .cohesion
            .items
            .iter()
            .find(|r| r.component == id)
            .unwrap()
    };
    assert_eq!((row("core").owned_files, row("core").cohesion), (1, None));
    assert_eq!(row("core_sub").owned_files, 2);
}

#[test]
fn vet_notes_umbrella_header_mediated_c_absences() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("c_umbrella", &[]).copy_dir(fixture_path(
        "vet/vet_notes_umbrella_header_mediated_c_absences",
    ));

    let report = open_engine(&repo).vet(&VetOptions::default()).unwrap();
    let absence = report
        .absences
        .items
        .iter()
        .find(|row| row.from == "comp_a" && row.to == "comp_b")
        .unwrap();
    assert_eq!(absence.transitive, 1);
}
