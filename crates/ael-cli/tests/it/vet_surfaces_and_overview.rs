use std::fmt::Write as _;

use ael_testkit::TestRepo;
use serde_json::Value;

use crate::{assert_daemon_parity, replay_json, run, run_json, run_text, spec_kcl};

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
    for receiver in (0..competitors)
        .map(|i| format!("Api{i}"))
        .chain(["Peer".to_owned()])
    {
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
            &spec_kcl(&format!(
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

fn review_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("review", &[])
        .write("src/db.ts", "export const db = 1;\n")
        .write("src/util.ts", "export const util = 2;\n")
        .write("loose.ts", "export const loose = 3;\n")
        .write("tests/api.test.ts", "test('api', () => {});\n")
        .spec(
            "system.k",
            &spec_kcl(
                r#"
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
"#,
            ),
        );
    for n in 0..6 {
        repo.write(
            "src/api.ts",
            &format!("import {{ db }} from './db';\nimport {{ util }} from './util';\nexport function serve() {{ return db + util + {n}; }}\nexport function serve_client() {{ return serve(); }}\n"),
        )
        .write("src/db.ts", &format!("export const db = {n};\n"));
        repo.commit(&format!("rev {n}"));
    }
    repo
}

#[test]
fn surfaces_ranks_tiers_scopes_go_packages_and_dedups_c_prototypes() {
    // Tier 2 Go receiver stays package-scoped (excludes unrelated `auth::Server`).
    let go = TestRepo::non_git();
    go.write("go.mod", "module example.org/app\n\ngo 1.22\n")
        .write(
            "internal/server/evaluation/eval.go",
            "package evaluation\ntype Server struct{}\nfunc (s *Server) Boolean() bool { return true }\nfunc (s *Server) Batch() bool { return true }\n",
        )
        .write(
            "internal/server/evaluation/ofrep.go",
            "package evaluation\nfunc (s *Server) OFREPFlagEvaluation() bool { return true }\n",
        )
        .write(
            "internal/server/auth/server.go",
            "package auth\ntype Server struct{}\nfunc (s *Server) Ping() bool { return true }\n",
        )
        .with_kcl_mod("goserver", &[])
        .spec(
            "system.k",
            &spec_kcl(
                r#"
ael.Component("server") { title = "Server", statement = "Eval server." }
ael.Operation(ref.component("server"), "Boolean") { title = "Boolean", statement = "Evaluates." }
impl.Bind(ref.component("server")) { code = [impl.glob("internal/server/**")] }
impl.Bind(ref.component("server").operation("Boolean")) {
    code = [impl.symbol("Server::Boolean", "internal/server/evaluation/eval.go")]
}
"#,
            ),
        );
    let go_rep = run_json(
        go.root(),
        &["vet", "--section", "surfaces", "--json"],
        false,
    );
    let cands: Vec<&Value> = go_rep["surfaces"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["candidates"].as_array().unwrap())
        .collect();
    for expected in ["Server::Batch", "Server::OFREPFlagEvaluation"] {
        assert_eq!(
            cands.iter().find(|r| r["qualified"] == expected).unwrap()["tier"],
            "modeled_receiver"
        );
    }
    assert!(cands.iter().all(|r| r["qualified"] != "Server::Ping"));

    // Tier 4 free functions, exclusions, symbol-owner `--component` focus, C dedup, and advisory-only `check`.
    let mixed = TestRepo::non_git();
    mixed
        .write("package.json", "{ \"name\": \"mixed\" }\n")
        .write(
            "src/shared.ts",
            "export function connect(): boolean { return true; }\n\
export function alphaInner(): boolean { return true; }\n\
export function alpha(): boolean { return alphaInner(); }\n\
export class Beta {\n\
    runInner(): boolean { return true; }\n\
    run(): boolean { return this.runInner(); }\n\
}\n",
        )
        .write("include/net.h", "int net_open(void);\nint connect(void);\n")
        .write("csrc/unanchored.c", "int connect(void) { return 0; }\n")
        .with_kcl_mod("mixed", &[])
        .spec(
            "system.k",
            &spec_kcl(
                r#"
ael.Component("alpha") { title = "Alpha", statement = "Alpha." }
ael.Component("beta") { title = "Beta", statement = "Symbol owner for Beta." }
ael.Component("cnet") { title = "C Net", statement = "C net." }
ael.Operation(ref.component("alpha"), "alpha_op") { title = "Alpha", statement = "Alpha." }
ael.Operation(ref.component("beta"), "beta_op") { title = "Beta", statement = "Beta." }
ael.Operation(ref.component("cnet"), "net_open") { title = "Open", statement = "Opens." }
impl.Bind(ref.component("alpha")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("beta")) { code = [impl.symbol("Beta", "src/shared.ts")] }
impl.Bind(ref.component("cnet")) { code = [impl.glob("include/**"), impl.glob("csrc/**")] }
impl.Bind(ref.component("alpha").operation("alpha_op")) { code = [impl.symbol("alphaInner", "src/shared.ts")] }
impl.Bind(ref.component("beta").operation("beta_op")) { code = [impl.symbol("Beta::runInner", "src/shared.ts")] }
impl.Bind(ref.component("cnet").operation("net_open")) { code = [impl.symbol("net_open", "include/net.h")] }
"#,
            ),
        );

    let beta = run_json(
        mixed.root(),
        &[
            "vet",
            "--section",
            "surfaces",
            "--component",
            "beta",
            "--json",
        ],
        false,
    );
    let beta_names: Vec<&str> = beta["surfaces"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["candidates"].as_array().unwrap())
        .map(|c| c["qualified"].as_str().unwrap())
        .collect();
    assert!(beta_names.contains(&"Beta::run") && !beta_names.contains(&"alpha"));

    let cnet = run_json(
        mixed.root(),
        &[
            "vet",
            "--section",
            "surfaces",
            "--component",
            "cnet",
            "--json",
        ],
        false,
    );
    let cnet_names: Vec<&str> = cnet["surfaces"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["candidates"].as_array().unwrap())
        .map(|c| c["qualified"].as_str().unwrap())
        .collect();
    assert!(cnet_names.contains(&"connect"));

    // Surfaces remain advisory only and never affect `ael check`.
    let check = run(mixed.root(), &["check", "--strict"], false);
    assert!(!String::from_utf8_lossy(&check.stdout).contains("surface"));
}

#[test]
fn surfaces_tier1_precedes_lower_tiers_pages_groups_and_matches_daemon() {
    let repo = crowded_api(21, 35);
    let all = run_json(
        repo.root(),
        &["vet", "--section", "surfaces", "--limit", "0", "--json"],
        false,
    );
    let groups = all["surfaces"]["items"].as_array().unwrap();
    assert_eq!(groups.len(), 23);

    // Group pagination preserves JSON completeness; lower-tier counts do not alter group ordering.
    let first = assert_daemon_parity(repo.root(), &["vet", "--section", "surfaces", "--json"]);
    assert_eq!(
        first["surfaces"]["items"].as_array().unwrap(),
        &groups[..20]
    );
    assert_eq!(
        first["surfaces"]["items"],
        run_json(
            crowded_api(21, 0).root(),
            &["vet", "--section", "surfaces", "--json"],
            false
        )["surfaces"]["items"]
    );
    let last = replay_json(
        repo.root(),
        first["surfaces"]["next_command"].as_str().unwrap(),
    );
    assert_eq!(last["surfaces"]["items"].as_array().unwrap(), &groups[20..]);

    // Default Markdown renders every Tier-1 API family first with recipes, then caps lower-tier previews.
    let compact = run_text(crowded_api(0, 35).root(), &["vet", "--section", "surfaces"]);
    assert!(
        compact.contains("impl.symbol(\"serve_client\"")
            && !compact.contains("impl.symbol(\"Peer::other_0\"")
    );
    assert_eq!(compact.matches("`Peer::other_").count(), 3);
    assert!(compact.contains("32 omitted"));

    let full = run_text(
        crowded_api(0, 35).root(),
        &["vet", "--section", "surfaces", "--full"],
    );
    assert_eq!(full.matches("`Peer::other_").count(), 35);
}

#[test]
fn vet_section_planning_and_bounded_overview() {
    let repo = review_repo();
    let full = run_json(repo.root(), &["vet", "--limit", "1", "--json"], false);
    for (section, fields) in [
        (
            "obligations",
            &["obligations", "status_counts", "precision_counts"][..],
        ),
        ("surfaces", &["surfaces", "surfaces_candidate_count"][..]),
        ("divergences", &["divergences"][..]),
        ("cohesion", &["cohesion", "cycles"][..]),
    ] {
        let selected = run_json(
            repo.root(),
            &["vet", "--section", section, "--limit", "1", "--json"],
            false,
        );
        assert_eq!(selected["selected_section"], section);
        for f in fields {
            assert_eq!(selected.get(*f), full.get(*f), "{section}.{f}");
        }
    }
    let ob_md = run_text(repo.root(), &["vet", "--section", "obligations"]);
    assert!(!ob_md.contains("**Files:**") && !ob_md.contains("**Git:**"));

    // Overview shares one budget, surfaces exceptions once, and avoids verbose sections.
    let overview = run_text(repo.root(), &["vet"]);
    assert_eq!(overview.matches("`invariant.missing`").count(), 1);
    assert!(overview.contains("`serve_client`") && overview.contains("## Failing `forbids`"));
    assert!(
        !overview.contains("## Divergences") && !overview.contains("## Declared unverified gaps")
    );

    // Adding a cycle surfaces it cleanly in the overview.
    repo.write(
        "src/db.ts",
        "import { serve } from './api';\nexport const db = serve();\n",
    );
    let with_cycle = run_text(repo.root(), &["vet"]);
    assert!(
        with_cycle.contains("import cycle") && with_cycle.contains("ael vet --section cohesion")
    );
}
