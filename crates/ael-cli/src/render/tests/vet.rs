use ael_engine::{Engine, EngineConfig, VetOptions, init_workspace_with_auto_ignores};
use ael_testkit::{TestRepo, kcl};

#[test]
fn vet_handles_empty_workspace_without_k_files() {
    let repo = TestRepo::non_git();
    repo.write("src/api/handler.ts", "export function handle() {}\n")
        .write("src/db/store.ts", "export function save() {}\n");
    init_workspace_with_auto_ignores(repo.root(), Some("empty_demo"), &[], &[]).unwrap();

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine.vet(&VetOptions::default()).unwrap();
    assert!(report.empty_spec);
    assert_eq!(report.component_count, 0);
    assert_eq!(report.unowned_files, 2);
    assert_eq!(report.unowned_prefixes.total, 2);
    let md = crate::render::vet(&report);
    assert!(md.starts_with("# AEL vet"), "{md}");
    assert!(
        md.contains("src/api") && !md.contains("| Directory prefix"),
        "{md}"
    );
    assert!(
        md.contains("## Coverage") && !md.contains("## Agreements"),
        "{md}"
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
ael.Component("core") {
    title = "Core"
    statement = "Core parent."
}
ael.Component("core_sub") {
    title = "Core Sub"
    statement = "Nested child subsystem."
    parent = ref.component("core")
    uses = [ref.component("axios")]
}
ael.Component("axios") {
    title = "Axios"
    statement = "External HTTP client."
    external = True
}

impl.Bind(ref.component("core")) { owns = [impl.glob("src/core/**")] }
impl.Bind(ref.component("core_sub")) { owns = [impl.glob("src/core/sub/**")] }
impl.Bind(ref.component("axios")) { packages = ["axios"] }
"#),
    );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine
        .vet(&VetOptions {
            git_window: 0,
            ..Default::default()
        })
        .unwrap();
    // Nested parent+child globs must NOT be flagged as multi-owned or create spurious divergences.
    assert_eq!(
        report.multi_owned_files, 0,
        "{:?}",
        report.multi_owned.items
    );
    assert!(
        report.divergences.items.is_empty(),
        "nested child must not diverge against parent: {:?}",
        report.divergences.items
    );
    // External component `axios` must not appear in neutral one-way edges.
    assert!(
        report
            .one_way_edges
            .items
            .iter()
            .all(|e| e.to != "axios" && e.from != "axios"),
        "{:?}",
        report.one_way_edges.items
    );
    // `core` has 1 primary file (`src/core/root.ts`) and 0/0 edges -> cohesion is None (`—`).
    let core_row = report
        .cohesion
        .items
        .iter()
        .find(|r| r.component == "core")
        .unwrap();
    assert_eq!(core_row.owned_files, 1);
    assert_eq!(core_row.cohesion, None);
    let sub_row = report
        .cohesion
        .items
        .iter()
        .find(|r| r.component == "core_sub")
        .unwrap();
    assert_eq!(sub_row.owned_files, 2);

    let summary = crate::render::vet(&report);
    assert!(summary.contains("**Git:** disabled"));
    let clean = summary
        .lines()
        .find(|line| line.starts_with("Clean: "))
        .unwrap();
    assert!(clean.contains("0 divergences") && clean.contains("0 failing forbids"));
    assert!(!clean.contains("co-change"));
    assert!(
        !summary.contains(" (0)") && !summary.contains("\n\n\n"),
        "{summary}"
    );
    assert!(summary.contains("ael vet --section cohesion"));
    assert!(!summary.contains("Fan-in"));
    let metrics = engine
        .vet(&VetOptions {
            section: Some("cohesion".into()),
            git_window: 0,
            ..Default::default()
        })
        .unwrap();
    let detail = crate::render::vet(&metrics);
    assert!(
        detail.contains("Fan-in") && detail.contains("`core_sub`"),
        "{detail}"
    );
}

#[test]
fn vet_notes_umbrella_header_mediated_c_absences() {
    let repo = TestRepo::new();
    repo.with_kcl_mod("c_umbrella", &[]);
    repo.write("src/b.h", "int b_fn(void);\n");
    repo.write("src/server.h", "#include \"b.h\"\n");
    repo.write(
        "src/a.c",
        "#include \"server.h\"\nint a_fn(void) { return b_fn(); }\n",
    );
    repo.spec(
        "system.k",
        &kcl(r#"
ael.Component("comp_a") {
    title = "A"
    statement = "Calls B through umbrella header."
    uses = [ael.Use(ref.component("comp_b")) { purpose = "Runtime call via server.h." }]
}
ael.Component("comp_b") { title = "B", statement = "B header." }
ael.Component("umbrella") { title = "Umbrella", statement = "Shared header." }

impl.Bind(ref.component("comp_a")) { owns = [impl.glob("src/a.c")] }
impl.Bind(ref.component("comp_b")) { owns = [impl.glob("src/b.h")] }
impl.Bind(ref.component("umbrella")) { owns = [impl.glob("src/server.h")] }
"#),
    );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine
        .vet(&VetOptions {
            git_window: 0,
            ..Default::default()
        })
        .unwrap();
    let absence = report
        .absences
        .items
        .iter()
        .find(|row| row.from == "comp_a" && row.to == "comp_b")
        .expect("comp_a -> comp_b absence");
    assert_eq!(absence.transitive, 1);

    assert!(
        crate::render::vet(&report)
            .contains("0 direct, 1 transitive *(likely umbrella-header mediated)*")
    );
}

#[test]
fn vet_cohesion_section_separates_heading_table_and_pagination() {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("demo", &[])
        .write("src/a/mod.rs", "pub fn a() {}\n")
        .write("src/b/mod.rs", "pub fn b() {}\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("a") { title = "A", statement = "Component A." }
ael.Component("b") { title = "B", statement = "Component B." }
impl.Bind(ref.component("a")) { owns = [impl.glob("src/a/**")] }
impl.Bind(ref.component("b")) { owns = [impl.glob("src/b/**")] }
"#),
        );

    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let report = engine
        .vet(&VetOptions {
            section: Some("cohesion".into()),
            limit: 1,
            git_window: 0,
            ..Default::default()
        })
        .unwrap();
    let md = crate::render::vet(&report);
    assert!(
        md.contains("\n\n## Component cohesion (2)\n\n| Component |"),
        "{md}"
    );
    assert!(md.contains("\n\n_Showing 1–1 of 2."), "{md}");

    let focused = engine
        .vet(&VetOptions {
            components: vec!["a".into()],
            limit: 1,
            git_window: 0,
            ..Default::default()
        })
        .unwrap();
    let focused_md = crate::render::vet(&focused);
    assert!(
        focused_md.contains("List metrics with `ael vet --section cohesion --component a`."),
        "{focused_md}"
    );
    assert!(!focused_md.contains("\n\n\n"), "{focused_md}");
}
