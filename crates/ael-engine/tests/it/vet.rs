use crate::open_engine;
use ael_engine::{VetOptions, init_workspace_with_auto_ignores};
use ael_testkit::{TestRepo, kcl};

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
    repo.write("src/core/root.ts", "export const r = 1;\n")
        .write(
            "src/core/sub/a.ts",
            "import { b } from './b';\nimport axios from 'axios';\nexport const a = b + Number(Boolean(axios));\n",
        )
        .write("src/core/sub/b.ts", "export const b = 2;\n");
    init_workspace_with_auto_ignores(repo.root(), Some("nested_demo"), &[], &[]).unwrap();
    repo.spec(
        "system.k",
        &kcl(r#"
ael.Component("core") { title = "Core", statement = "Core parent." }
ael.Component("core_sub") {
    title = "Core Sub", statement = "Nested child subsystem."
    parent = ref.component("core"), uses = [ref.component("axios")]
}
ael.Component("axios") { title = "Axios", statement = "External HTTP client.", external = True }
impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**")] }
impl.Bind(ref.component("core_sub")) { code = [impl.glob("src/core/sub/**")] }
impl.Bind(ref.component("axios")) { code = [impl.package("axios")] }
"#),
    );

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
    repo.with_kcl_mod("c_umbrella", &[])
        .write("src/b.h", "int b_fn(void);\n")
        .write("src/server.h", "#include \"b.h\"\n")
        .write(
            "src/a.c",
            "#include \"server.h\"\nint a_fn(void) { return b_fn(); }\n",
        )
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("comp_a") {
    title = "A", statement = "Calls B through umbrella header."
    uses = [ael.Use(ref.component("comp_b")) { purpose = "Runtime call via server.h." }]
}
ael.Component("comp_b") { title = "B", statement = "B header." }
ael.Component("umbrella") { title = "Umbrella", statement = "Shared header." }
impl.Bind(ref.component("comp_a")) { code = [impl.glob("src/a.c")] }
impl.Bind(ref.component("comp_b")) { code = [impl.glob("src/b.h")] }
impl.Bind(ref.component("umbrella")) { code = [impl.glob("src/server.h")] }
"#),
        );

    let report = open_engine(&repo).vet(&VetOptions::default()).unwrap();
    let absence = report
        .absences
        .items
        .iter()
        .find(|row| row.from == "comp_a" && row.to == "comp_b")
        .unwrap();
    assert_eq!(absence.transitive, 1);
}
