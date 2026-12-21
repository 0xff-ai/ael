use std::fmt::Write as _;
use std::process::Command;

use ael_testkit::{TestRepo, kcl};
use serde_json::Value;

fn vet(repo: &TestRepo, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(repo.root())
        .env("AEL_NO_DAEMON", "1")
        .arg("vet")
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn json(repo: &TestRepo, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.push("--json");
    serde_json::from_str(&vet(repo, &args)).unwrap()
}

fn crowded_api(competitors: usize, methods: usize) -> TestRepo {
    let repo = TestRepo::non_git();
    let mut code = String::from(
        "fn serve_client_with_lifecycle_and_ct() {}\n\
         pub fn serve_client() { serve_client_with_lifecycle_and_ct() }\n\
         pub fn serve_client_with_ct() { serve_client_with_lifecycle_and_ct() }\n\
         pub fn serve_client_with_lifecycle() { serve_client_with_lifecycle_and_ct() }\n",
    );
    let mut anchors =
        vec![r#"impl.symbol("serve_client_with_lifecycle_and_ct", "src/lib.rs")"#.to_owned()];
    let receivers = (0..competitors)
        .map(|i| format!("Api{i}"))
        .chain(["Peer".to_owned()]);
    for receiver in receivers {
        writeln!(
            code,
            "pub struct {receiver};\nimpl {receiver} {{\n fn send_request(&self) {{}}"
        )
        .unwrap();
        for suffix in ["one", "two", "three", "four"] {
            writeln!(code, " pub fn send_request_{suffix}(&self) {{}}").unwrap();
        }
        if receiver == "Peer" {
            for i in 0..methods {
                writeln!(code, " pub fn other_{i}(&self) {{}}").unwrap();
            }
        }
        code.push_str("}\n");
        anchors.push(format!(
            r#"impl.symbol("{receiver}::send_request", "src/lib.rs")"#
        ));
    }
    repo.write("src/lib.rs", &code)
        .with_kcl_mod("crowded", &[])
        .spec(
            "system.k",
            &kcl(&format!(
                r#"
ael.Component("client") {{ title = "Client", statement = "Client API." }}
impl.Bind(ref.component("client")) {{ code = [impl.glob("src/**")] }}
ael.Operation(ref.component("client"), "serve") {{ title = "Serve", statement = "Serves clients." }}
impl.Bind(ref.component("client").operation("serve")) {{ code = [{}] }}
"#,
                anchors.join(", ")
            )),
        );
    repo
}

#[test]
fn api_families_precede_previews_across_group_pages() {
    let repo = crowded_api(21, 35);
    let args = ["--section", "surfaces"];
    let all = json(&repo, &["--section", "surfaces", "--limit", "0"]);
    let groups = all["surfaces"]["items"].as_array().unwrap();
    assert_eq!(groups.len(), 23);
    let peer = &groups[21];
    assert_eq!(peer["group"], "Peer");
    assert_eq!(peer["candidates"].as_array().unwrap().len(), 39);
    assert_eq!(peer["best_tier_count"], 4);
    assert_eq!(all["surfaces_candidate_count"], 126);
    let first = json(&repo, &args);
    assert_eq!(
        first["surfaces"]["items"].as_array().unwrap(),
        &groups[..20]
    );
    assert_eq!(
        first["surfaces"]["items"],
        json(&crowded_api(21, 0), &args)["surfaces"]["items"]
    );
    let next = first["surfaces"]["next_command"].as_str().unwrap();
    let last = json(&repo, &next.split_whitespace().skip(2).collect::<Vec<_>>());
    assert_eq!(last["surfaces"]["items"].as_array().unwrap(), &groups[20..]);
    assert!(last["surfaces"]["next_command"].is_null());
    let md = vet(&repo, &args);
    for candidate in groups
        .iter()
        .flat_map(|g| g["candidates"].as_array().unwrap())
    {
        let name = candidate["qualified"].as_str().unwrap();
        assert_eq!(
            md.matches(&format!("`{name}`")).count(),
            usize::from(candidate["tier"] == "api_family"),
            "{name}"
        );
    }
    assert!(md.contains("35 omitted") && md.contains("ael vet --section surfaces --limit 0"));
}

#[test]
fn lower_tiers_share_the_remaining_budget_and_expand_on_demand() {
    let repo = crowded_api(0, 35);
    let md = vet(&repo, &["--section", "surfaces"]);
    assert_eq!(md.matches("`Peer::other_").count(), 3);
    assert!(
        md.contains("impl.symbol(\"serve_client\"")
            && !md.contains("impl.symbol(\"Peer::other_0\"")
            && md.contains("--full")
    );
    assert!(md.find("`serve_client`").unwrap() < md.find("`Peer::other_0`").unwrap());
    assert_eq!(md.matches("same identifier family").count(), 2);
    assert!(md.contains("32 omitted"));
    let limited = vet(&repo, &["--section", "surfaces", "--limit", "8"]);
    assert_eq!(limited.matches("`Peer::other_").count(), 1);
    let all = vet(&repo, &["--section", "surfaces", "--limit", "0"]);
    assert_eq!(all.matches("`Peer::other_").count(), 35);
}

fn review_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("review", &[])
        .write("src/db.ts", "export const db = 1;\n")
        .write("src/util.ts", "export const util = 2;\n")
        .write("loose.ts", "export const loose = 3;\n")
        .write("tests/api.test.ts", "test('api', () => {});\n")
        .spec("system.k", &kcl(r#"
ael.Component("api") {
    title = "API", statement = "Serves requests."
    uses = [ref.component("util"), ref.component("quiet")]
    forbids = [ref.component("db")]
}
ael.Component("db") { title = "DB", statement = "Storage." }
ael.Component("util") { title = "Utilities", statement = "Shared code." }
ael.Component("quiet") { title = "Quiet", statement = "No imports." }
ael.Config(ref.component("api"), "unused") { title = "Unused", statement = "Unused.", set_at = "boot" }
ael.Operation(ref.component("api"), "serve") { title = "Serve", statement = "Serves clients." }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api.ts")] }
impl.Bind(ref.component("db")) { code = [impl.glob("src/db.ts")] }
impl.Bind(ref.component("util")) { code = [impl.glob("src/util.ts")] }
impl.Bind(ref.component("api").operation("serve")) {
    code = [impl.symbol("serve", "src/api.ts")]
    verifiers = [impl.file("tests/api.test.ts")]
    gaps = [impl.Gap { reason = "Timeout path untested." }]
}
ael.Invariant("missing") { title = "Missing", statement = "No tests.", scope = [ref.component("api")] }
"#));
    for n in 0..6 {
        repo.write("src/api.ts", &format!("import {{ db }} from './db';\nimport {{ util }} from './util';\nexport function serve() {{ return db + util + {n}; }}\nexport function serve_client() {{ return serve(); }}\n"))
            .write("src/db.ts", &format!("export const db = {n};\n"));
        repo.commit(&format!("revision {n}"));
    }
    repo
}

#[test]
fn selected_sections_are_exact_projections_of_the_full_report() {
    let sections: &[(&str, &[&str])] = &[
        (
            "obligations",
            &[
                "obligations",
                "status_counts",
                "precision_counts",
                "omitted_status_counts",
            ],
        ),
        ("gaps", &["gaps"]),
        ("questions", &["questions", "advisories"]),
        ("evidence", &["evidence"]),
        (
            "surfaces",
            &[
                "surfaces",
                "surfaces_candidate_count",
                "surfaces_unbindable_count",
            ],
        ),
        (
            "coverage",
            &[
                "unowned_prefixes",
                "owned_files",
                "unowned_files",
                "multi_owned_files",
                "multi_owned",
            ],
        ),
        ("multi-owned", &["multi_owned", "multi_owned_files"]),
        ("agreements", &["agreements"]),
        ("divergences", &["divergences"]),
        ("absences", &["absences"]),
        ("failing-forbids", &["failing_forbids"]),
        ("one-way", &["one_way_edges"]),
        (
            "cochange",
            &["git", "cross_boundary_cochange", "prod_test_cochange"],
        ),
        ("cohesion", &["cohesion", "cycles"]),
    ];
    for repo in [review_repo(), TestRepo::non_git()] {
        let full = json(&repo, &["--limit", "1"]);
        for &(name, fields) in sections {
            let selected = json(&repo, &["--section", name, "--limit", "1"]);
            assert_eq!(selected["selected_section"], name);
            for field in sections.iter().flat_map(|(_, fields)| *fields) {
                if fields.contains(field) {
                    assert!(full.get(field).is_some(), "{field}");
                    assert_eq!(selected.get(field), full.get(field), "{name}.{field}");
                } else {
                    assert!(
                        selected.get(field).is_none(),
                        "{name} unexpectedly reports {field}"
                    );
                }
            }
        }
        let md = vet(&repo, &["--section", "obligations"]);
        assert!(
            !md.contains("**Files:**") && !md.contains("**Git:**"),
            "{md}"
        );
    }
}

#[test]
fn ledger_counts_every_status_and_precision_before_paging() {
    let repo = review_repo();
    let all = json(&repo, &["--section", "obligations", "--limit", "0"]);
    let page = json(
        &repo,
        &["--section", "obligations", "--limit", "1", "--offset", "1"],
    );
    assert_eq!(
        all["status_counts"],
        serde_json::json!({
            "broken": 0, "missing": 1, "gap_declared": 0, "partial": 1,
            "indirect": 0, "broad_only": 0, "linked": 0
        })
    );
    assert_eq!(
        all["precision_counts"],
        serde_json::json!({
            "none": 1, "broad_only": 1, "targeted": 0, "mixed": 0
        })
    );
    assert_eq!(page["status_counts"], all["status_counts"]);
    assert_eq!(page["precision_counts"], all["precision_counts"]);
    assert_eq!(page["omitted_status_counts"]["missing"], 1);
    assert_eq!(page["omitted_status_counts"]["partial"], 0);
    assert!(
        all["omitted_status_counts"]
            .as_object()
            .unwrap()
            .values()
            .all(|count| count == 0)
    );
    let filtered = json(&repo, &["--section", "obligations", "--status", "partial"]);
    assert_eq!(filtered["status_counts"]["missing"], 0);
    assert_eq!(filtered["precision_counts"]["broad_only"], 1);
    let md = vet(&repo, &["--section", "obligations", "--limit", "1"]);
    let (header, _) = md.split_once("`invariant.missing`").unwrap();
    assert!(header.contains("partial 1") && header.contains("broad_only 1"));
    let omitted = header
        .lines()
        .find(|line| line.contains("Omitted"))
        .unwrap();
    assert!(omitted.contains("partial 1") && omitted.contains("missing 0"));
}

#[test]
fn compact_rows_keep_exceptions_and_full_expands_the_evidence() {
    let repo = review_repo();
    repo.spec("broken.k", &kcl(r#"
ael.Invariant("broken") { title = "Broken", statement = "Bad link.", scope = [ref.component("api")] }
impl.Bind(ref.invariant("broken")) {
    verifiers = [impl.file("tests/absent.ts")]
    gaps = [impl.Gap { reason = "Recovery untested." }]
}
"#));
    let md = vet(&repo, &["--section", "obligations"]);
    let partial = md
        .lines()
        .find(|line| line.contains("`operation.api::serve`"))
        .unwrap();
    assert!(
        partial.contains("[partial | broad_only]")
            && partial.contains("1 verifier")
            && partial.contains("Timeout path untested.")
    );
    let broken = md
        .lines()
        .find(|line| line.contains("`invariant.broken`"))
        .unwrap();
    assert!(
        broken.contains("tests/absent.ts")
            && broken.contains("unresolved")
            && broken.contains("Recovery untested."),
        "{md}"
    );
    assert!(!md.contains("tests/api.test.ts"));
    assert!(md.contains("--full"));
    let full = vet(&repo, &["--section", "obligations", "--full"]);
    assert!(full.contains("tests/api.test.ts") && full.contains("Timeout path untested."));
    let first = vet(
        &repo,
        &["--section", "obligations", "--full", "--limit", "1"],
    );
    assert!(
        first
            .lines()
            .any(|line| line.contains("--offset 1") && line.contains("--full"))
    );
    let structured = json(&repo, &["--section", "obligations"]);
    assert_eq!(
        structured,
        json(&repo, &["--section", "obligations", "--full"])
    );
    assert!(
        structured["obligations"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["verifiers"][0]["file"] == "tests/api.test.ts")
    );
    let surfaces = vet(&crowded_api(0, 35), &["--section", "surfaces", "--full"]);
    assert_eq!(surfaces.matches("`Peer::other_").count(), 35);
    assert!(surfaces.contains("impl.symbol("));
    let full_page = vet(
        &crowded_api(0, 35),
        &["--section", "surfaces", "--full", "--limit", "1"],
    );
    assert!(
        full_page
            .lines()
            .any(|line| line.contains("--offset 1") && line.contains("--full"))
    );
}

#[test]
fn overview_shares_one_budget_and_surfaces_actionable_exceptions_once() {
    let repo = review_repo();
    let md = vet(&repo, &[]);
    for finding in [
        "**Files:**",
        "**Precision**",
        "missing 1",
        "`invariant.missing`",
        "Timeout path untested.",
        "`serve_client`",
        "## Failing `forbids`",
    ] {
        assert_eq!(md.matches(finding).count(), 1, "{finding}: {md}");
    }
    assert_eq!(md.matches("src/api.ts:1").count(), 1);
    assert!(!md.contains("## Divergences"), "{md}");
    assert!(vet(&repo, &["--section", "divergences"]).contains("src/api.ts:1"));
    let limited = vet(&repo, &["--limit", "4"]);
    assert!(limited.contains("loose.ts"), "{limited}");
    assert!(
        !md.contains("## Engineering questions")
            && !md.contains("## Neutral one-way")
            && !md.contains("## Declared unverified gaps")
    );
    let crowded = crowded_api(21, 35);
    let mut spec = String::new();
    for i in 0..30 {
        writeln!(spec, r#"ael.Invariant("gap_{i}") {{ title = "Gap", statement = "Untested.", scope = [ref.component("client")] }}"#).unwrap();
    }
    crowded.spec("gaps.k", &kcl(&spec));
    for limit in [1, 5, 20, 100] {
        let md = vet(&crowded, &["--limit", &limit.to_string()]);
        let rows = md.lines().filter(|line| line.starts_with("- ")).count();
        assert!((1..=limit.min(20)).contains(&rows), "{md}");
        assert!(
            md.contains("missing 31")
                && md.contains("ael vet --section obligations")
                && md.contains("ael vet --section surfaces"),
            "{md}"
        );
        assert!(!md.contains("Peer::other_") && !md.contains("impl.symbol("));
    }
}

#[test]
fn lower_tier_groups_get_a_first_preview_before_any_get_a_second() {
    let repo = crowded_api(0, 35);
    let code = std::fs::read_to_string(repo.root().join("src/lib.rs")).unwrap();
    repo.write(
        "src/lib.rs",
        &format!("{code}\npub fn unrelated_entry() {{}}\n"),
    );
    // Seven family members leave two preview slots for a receiver and a free function.
    let md = vet(&repo, &["--section", "surfaces", "--limit", "9"]);
    assert!(
        md.contains("`Peer::other_0`") && md.contains("`unrelated_entry`"),
        "{md}"
    );
    assert!(!md.contains("`Peer::other_1`"));
    assert!(md.contains("34 omitted"));
}

#[test]
fn engine_plans_before_loading_changed_entities() {
    use ael_engine::{Engine, EngineConfig, GitRev, VetOptions};

    let repo = review_repo();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    let opts = VetOptions {
        section: Some("surfaces".into()),
        changed: true,
        base: Some(GitRev::parse("nonexistent-branch").unwrap()),
        ..Default::default()
    };
    assert_eq!(engine.vet(&opts).unwrap().surfaces.total, 1);
}

#[test]
fn cohesion_paging_is_independent_of_the_cochange_window() {
    let repo = review_repo();
    let full = json(&repo, &["--limit", "1", "--git-window", "5"]);
    let selected = json(
        &repo,
        &["--section", "cohesion", "--limit", "1", "--git-window", "5"],
    );
    assert!(full["cohesion"]["next_command"].is_string());
    assert_eq!(full["cohesion"], selected["cohesion"]);
}

#[test]
fn overview_keeps_cycles_visible_and_links_to_truncated_advisories() {
    let repo = review_repo();
    repo.write("src/db.ts", "import { serve } from './api';\nexport const db = serve();\n")
        .spec("depth.k", &kcl(r#"
ael.Component("root") { title = "Root", statement = "Catchall." }
impl.Bind(ref.component("root")) { code = [impl.glob("src/**")] }
ael.State(ref.component("api"), "cold") { title = "Cold", statement = "Cold.", form = "model", phases = ["idle"] }
ael.State(ref.component("api"), "warm") { title = "Warm", statement = "Warm.", form = "model", phases = ["idle"] }
ael.State(ref.component("api"), "cycle") {
    title = "Cycle", statement = "Cycle.", form = "model"
    phases = ["idle", "active", "isolated"]
    transitions = [ael.Transition { from = "idle", to = "active", via = [ref.component("api").operation("serve")] }]
}
"#));
    let overview = vet(&repo, &[]);
    assert!(
        overview.contains("import cycle") && overview.contains("ael vet --section cohesion"),
        "{overview}"
    );
    assert!(
        overview.contains("1 more advisory") && overview.contains("ael vet --section questions"),
        "{overview}"
    );
    let questions = vet(&repo, &["--section", "questions"]);
    assert_eq!(
        questions.matches("depth/catchall-component").count(),
        1,
        "{questions}"
    );
    assert_eq!(questions.matches("depth/no-transitions").count(), 2);
    assert_eq!(questions.matches("depth/isolated-phase").count(), 1);
    let first = vet(&repo, &["--section", "questions", "--limit", "1"]);
    assert!(
        first.contains("depth/catchall-component") && first.contains("--offset 1"),
        "{first}"
    );
}

#[test]
fn empty_obligation_pages_have_no_blank_row() {
    let repo = review_repo();
    for args in [
        &["--section", "obligations", "--offset", "2"][..],
        &["--section", "obligations", "--status", "linked"],
    ] {
        let md = vet(&repo, args);
        assert!(md.contains("**Omitted**") && !md.contains("\n\n\n"), "{md}");
    }
}

#[test]
fn compact_surface_omissions_and_expansion_start_at_the_requested_group() {
    let repo = crowded_api(1, 35);
    let args = ["--section", "surfaces", "--offset", "1", "--limit", "8"];
    let md = vet(&repo, &args);
    assert!(md.contains("34 omitted"), "{md}");
    let continuation = md.lines().find(|line| line.contains("34 omitted")).unwrap();
    let command = continuation.split('`').nth(1).unwrap();
    let expanded = vet(
        &repo,
        &command.split_whitespace().skip(2).collect::<Vec<_>>(),
    );
    assert_eq!(expanded.matches("`Peer::other_").count(), 35);
    assert!(!expanded.contains("- `Api0::"));
    let last = vet(&repo, &["--section", "surfaces", "--offset", "2"]);
    assert!(
        last.contains("`serve_client`") && !last.contains("omitted"),
        "{last}"
    );
    let json = json(&repo, &args);
    assert_eq!(json["surfaces_candidate_count"], 46);
    assert_eq!(json["surfaces"]["total"], 3);
    assert_eq!(json["surfaces"]["offset"], 1);
}

#[test]
fn expanded_surfaces_continue_by_group_range() {
    let repo = crowded_api(1, 35);
    let md = vet(
        &repo,
        &[
            "--section",
            "surfaces",
            "--offset",
            "1",
            "--limit",
            "1",
            "--full",
        ],
    );
    let next = md.lines().find(|line| line.contains("--offset 2")).unwrap();
    assert!(
        next.contains("Showing 2–2 of 3 groups") && next.contains("--full"),
        "{md}"
    );
    assert!(!md.contains("omitted"));
    let command = next.split('`').nth(1).unwrap();
    let last = vet(
        &repo,
        &command.split_whitespace().skip(2).collect::<Vec<_>>(),
    );
    assert!(last.contains("`serve_client`") && last.contains("impl.symbol("));
    assert!(!last.contains("--offset") && !last.contains("Peer::"));
}
