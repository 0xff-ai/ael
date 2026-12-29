use crate::open_engine;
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
    repo.write("src/core/root.ts", "export const r = 1;\n")
        .write(
            "src/core/sub/a.ts",
            "import { b } from './b';\nimport axios from 'axios';\nexport const a = b + Number(Boolean(axios));\n",
        )
        .write("src/core/sub/b.ts", "export const b = 2;\n");
    init_workspace_with_auto_ignores(repo.root(), Some("nested_demo"), &[], &[]).unwrap();
    repo.write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("core") { title = "Core", statement = "Core parent.", binds = [impl.Bind {code = [impl.Glob("src/core/**")]}] }
            ael.Component("core_sub") {
                title = "Core Sub", statement = "Nested child subsystem."
                parent = ref.Component("core"), uses = [ref.Extern("axios")]
                binds = [impl.Bind {code = [impl.Glob("src/core/sub/**")]}]
            }
            ael.Extern("axios") { title = "Axios", statement = "External HTTP client.", binds = [impl.Bind {code = [impl.Package("axios")]}] }
        "#,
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
        .write_fixture(
            r#"
                //- .ael/system.k
                ael.Component("app") {
                    title = "App", statement = "Caller."
                    uses = [ref.Component("types")], forbids = [ref.Component("private")]
                    binds = [impl.Bind {code = [impl.Glob("app/**")]}]
                }
                ael.Component("types") { title = "Types", statement = "Shared types.", binds = [impl.Bind {code = [impl.Glob("types/**")]}] }
                ael.Component("private") { title = "Private", statement = "Implementation.", binds = [impl.Bind {code = [impl.Glob("private/**")]}] }

                //- types/api.ts
                export type Id = string;

                //- private/api.ts
                export type Secret = string;

                //- app/main.ts
                import type { Id } from '../types/api';
                import type { Secret } from '../private/api';
            "#,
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
        .write_fixture(
            r#"
                //- src/b.h
                int b_fn(void);

                //- src/server.h
                #include "b.h"

                //- src/a.c
                #include "server.h"
                int a_fn(void) { return b_fn(); }

                //- .ael/system.k
                ael.Component("comp_a") {
                    title = "A", statement = "Calls B through umbrella header."
                    uses = [ref.Component("comp_b", purpose = "Runtime call via server.h.")]
                    binds = [impl.Bind {code = [impl.Glob("src/a.c")]}]
                }
                ael.Component("comp_b") { title = "B", statement = "B header.", binds = [impl.Bind {code = [impl.Glob("src/b.h")]}] }
                ael.Component("umbrella") { title = "Umbrella", statement = "Shared header.", binds = [impl.Bind {code = [impl.Glob("src/server.h")]}] }
            "#,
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
        .write_fixture(
            r#"
                //- src/api.ts
                import { put } from './store';
                export const api = put;

                //- src/store.ts
                export const put = 1;

                //- .ael/system.k
                ael.Interface("store") { title = "Store", statement = "Accepts jobs.", mechanism = "api" }
                ael.Component("store") {
                    title = "Store"
                    statement = "Stores jobs."
                    implements = [ref.Interface("store")]
                    binds = [impl.Bind {code = [impl.Glob("src/store.ts")]}]
                }
                ael.Component("api") {
                    title = "API"
                    statement = "Submits jobs."
                    uses = [ref.Interface("store")]
                    binds = [impl.Bind {code = [impl.Glob("src/api.ts")]}]
                }
            "#,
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

#[test]
fn vet_excludes_erased_imports_from_cycles_cohesion_one_way_divergence_and_focus() {
    let repo = TestRepo::from_fixture(
        r#"
            //- src/a/erased.ts
            import type { BType } from '../b/b';
            export type AType = BType;

            //- src/a/runtime.ts
            import { bVal } from '../b/b';
            export const aVal = bVal;

            //- src/b/b.ts
            import type { AType } from '../a/erased';
            import type { CType } from '../c/c';
            export type BType = string;
            export const bVal = 1;
            export type Check = AType | CType;

            //- src/c/c.ts
            export type CType = number;

            //- .ael/system.k
            ael.Component("a") { **_doc, binds = [impl.Bind {code = [impl.Glob("src/a/**")]}] }
            ael.Component("b") { **_doc, binds = [impl.Bind {code = [impl.Glob("src/b/**")]}] }
            ael.Component("c") { **_doc, binds = [impl.Bind {code = [impl.Glob("src/c/**")]}] }
        "#,
    );
    let mut engine = open_engine(&repo);
    let report = engine.vet(&VetOptions::default()).unwrap();
    assert!(report.cycles.is_empty(), "{:?}", report.cycles);
    let [div] = report.divergences.items.as_slice() else {
        panic!("{:?}", report.divergences.items);
    };
    assert_eq!(
        (div.from.as_str(), div.to.as_str(), div.importing_files),
        ("a", "b", 1)
    );
    assert_eq!(div.samples, ["src/a/runtime.ts:1"]);
    let [one] = report.one_way_edges.items.as_slice() else {
        panic!("{:?}", report.one_way_edges.items);
    };
    assert_eq!((one.from.as_str(), one.to.as_str()), ("a", "b"));
    let stats = |r: &ael_engine::VetReport, id: &str| {
        let row = r.cohesion.items.iter().find(|r| r.component == id).unwrap();
        (
            row.internal_edges,
            row.external_edges,
            row.fan_in,
            row.fan_out,
            row.in_cycle,
        )
    };
    assert_eq!(
        (
            stats(&report, "a"),
            stats(&report, "b"),
            stats(&report, "c")
        ),
        (
            (0, 1, 0, 1, false),
            (0, 0, 1, 0, false),
            (0, 0, 0, 0, false)
        )
    );

    // Focusing on `b` must not pull `c` into cohesion through an erased-only edge.
    let focused = engine
        .vet(&VetOptions {
            components: vec!["b".to_owned()],
            ..VetOptions::default()
        })
        .unwrap();
    let focused_comps: Vec<_> = focused
        .cohesion
        .items
        .iter()
        .map(|r| r.component.as_str())
        .collect();
    assert_eq!(focused_comps, ["a", "b"]);

    // Paging past the end of a non-empty section flags `past_end`.
    let past = engine
        .vet(&VetOptions {
            section: Some("cohesion".to_owned()),
            offset: 10,
            ..VetOptions::default()
        })
        .unwrap();
    assert!(past.cohesion.is_past_end());
    assert_eq!(past.selected_section_past_end(), Some(("cohesion", 3, 3)));
}
