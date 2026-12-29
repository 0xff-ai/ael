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
ael.Extern("axios") { title = "Axios", statement = "External HTTP client." }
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

/// An erased import confirms a declared `uses` edge, but asks for no new one.
#[test]
fn erased_imports_confirm_declared_uses_without_adding_divergences() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("erased", &[])
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("app") {
    title = "App", statement = "Caller."
    uses = [ref.component("types")], forbids = [ref.component("private")]
}
ael.Component("types") { title = "Types", statement = "Shared types." }
ael.Component("private") { title = "Private", statement = "Implementation." }
impl.Bind(ref.component("app")) { code = [impl.glob("app/**")] }
impl.Bind(ref.component("types")) { code = [impl.glob("types/**")] }
impl.Bind(ref.component("private")) { code = [impl.glob("private/**")] }
"#),
        )
        .write("types/api.ts", "export type Id = string;\n")
        .write("private/api.ts", "export type Secret = string;\n")
        .write(
            "app/main.ts",
            "import type { Id } from '../types/api';\nimport type { Secret } from '../private/api';\n",
        );
    let mut engine = open_engine(&repo);
    let edges = |rows: &[ael_engine::VetEdgeRow]| -> Vec<_> {
        rows.iter()
            .map(|row| (row.from.clone(), row.to.clone()))
            .collect()
    };
    let edge = |to: &str| ("app".to_owned(), to.to_owned());

    let erased = engine.vet(&VetOptions::default()).unwrap();
    assert_eq!(edges(&erased.agreements.items), [edge("types")]);
    assert!(edges(&erased.divergences.items).is_empty());
    assert!(erased.absences.items.is_empty());
    assert!(erased.failing_forbids.items.is_empty());

    // The contract lists source imports, so an erased one stays visible to a reader.
    let contract = engine.edit_contracts(&["app/main.ts".into()]).unwrap();
    let wire = serde_json::to_value(contract).unwrap();
    assert_eq!(
        wire["items"][0]["contract"]["dependencies"][0]["observed_import_lines"],
        serde_json::json!([1])
    );

    repo.write(
        "app/main.ts",
        "import type { Id } from '../types/api';\nimport { type Secret } from '../private/api';\n",
    );
    let inline = open_engine(&repo).vet(&VetOptions::default()).unwrap();
    assert_eq!(edges(&inline.divergences.items), [edge("private")]);
    assert_eq!(inline.failing_forbids.items.len(), 1);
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
    uses = [ref.component("comp_b", purpose = "Runtime call via server.h.")]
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

#[test]
fn vet_ignores_an_interface_in_uses_that_shares_its_id_with_a_component() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("shared_id", &[])
        .write(
            "src/api.ts",
            "import { put } from './store';\nexport const api = put;\n",
        )
        .write("src/store.ts", "export const put = 1;\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Interface("store") { title = "Store", statement = "Accepts jobs.", mechanism = "api" }
ael.Component("store") { title = "Store", statement = "Stores jobs.", implements = [ref.interface("store")] }
ael.Component("api") { title = "API", statement = "Submits jobs.", uses = [ref.interface("store")] }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api.ts")] }
impl.Bind(ref.component("store")) { code = [impl.glob("src/store.ts")] }
"#),
        );
    let report = open_engine(&repo).vet(&VetOptions::default()).unwrap();
    assert!(report.agreements.items.is_empty());
    let undeclared: Vec<_> = report
        .divergences
        .items
        .iter()
        .map(|row| (row.from.as_str(), row.to.as_str()))
        .collect();
    assert_eq!(undeclared, [("api", "store")]);
}
