use ael_engine::{Engine, EngineConfig, VetOptions, init_workspace_with_auto_ignores};
use ael_testkit::{TestRepo, kcl};

fn open(repo: &TestRepo) -> Engine {
    Engine::new(EngineConfig::new(repo.root())).unwrap()
}

fn no_git() -> VetOptions {
    VetOptions {
        git_window: 0,
        ..Default::default()
    }
}

#[test]
fn vet_handles_empty_workspace_without_k_files() {
    let repo = TestRepo::non_git();
    repo.write("src/api/handler.ts", "export function handle() {}\n")
        .write("src/db/store.ts", "export function save() {}\n");
    init_workspace_with_auto_ignores(repo.root(), Some("empty_demo"), &[], &[]).unwrap();

    let report = open(&repo).vet(&VetOptions::default()).unwrap();
    assert!(report.empty_spec);
    assert_eq!(
        (
            report.component_count,
            report.unowned_files,
            report.unowned_prefixes.total
        ),
        (0, 2, 2)
    );
    let md = crate::render::vet(&report, true);
    assert!(md.starts_with("# AEL vet") && md.contains("src/api") && md.contains("## Coverage"));
    assert!(!md.contains("| Directory prefix") && !md.contains("## Agreements"));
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

    let mut engine = open(&repo);
    let report = engine.vet(&no_git()).unwrap();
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

    let summary = crate::render::vet(&report, true);
    let clean = summary
        .lines()
        .find(|line| line.starts_with("Clean: "))
        .unwrap();
    assert!(
        summary.contains("**Git:** disabled") && summary.contains("ael vet --section cohesion")
    );
    assert!(
        clean.contains("0 divergences")
            && clean.contains("0 failing forbids")
            && !clean.contains("co-change")
    );
    assert!(
        !summary.contains(" (0)") && !summary.contains("\n\n\n") && !summary.contains("Fan-in")
    );

    let detail = crate::render::vet(
        &engine
            .vet(&VetOptions {
                section: Some("cohesion".into()),
                ..no_git()
            })
            .unwrap(),
        false,
    );
    assert!(detail.contains("Fan-in") && detail.contains("`core_sub`"));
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

    let report = open(&repo).vet(&no_git()).unwrap();
    let absence = report
        .absences
        .items
        .iter()
        .find(|row| row.from == "comp_a" && row.to == "comp_b")
        .unwrap();
    assert_eq!(absence.transitive, 1);
    assert!(
        crate::render::vet(&report, true)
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
impl.Bind(ref.component("a")) { code = [impl.glob("src/a/**")] }
impl.Bind(ref.component("b")) { code = [impl.glob("src/b/**")] }
"#),
        );

    let mut engine = open(&repo);
    let md = crate::render::vet(
        &engine
            .vet(&VetOptions {
                section: Some("cohesion".into()),
                limit: 1,
                ..no_git()
            })
            .unwrap(),
        false,
    );
    assert!(
        md.contains("\n\n## Component cohesion (2)\n\n| Component |")
            && md.contains("\n\n_Showing 1–1 of 2.")
    );

    let focused_md = crate::render::vet(
        &engine
            .vet(&VetOptions {
                components: vec!["a".into()],
                limit: 1,
                ..no_git()
            })
            .unwrap(),
        true,
    );
    assert!(
        focused_md.contains("List metrics with `ael vet --section cohesion --component a`.")
            && !focused_md.contains("\n\n\n")
    );
}
