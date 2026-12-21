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
    assert!(md.find("`serve_client`").unwrap() < md.find("`Peer::other_0`").unwrap());
    assert_eq!(md.matches("same identifier family").count(), 2);
    assert!(md.contains("32 omitted"));
    let limited = vet(&repo, &["--section", "surfaces", "--limit", "8"]);
    assert_eq!(limited.matches("`Peer::other_").count(), 1);
    let all = vet(&repo, &["--section", "surfaces", "--limit", "0"]);
    assert_eq!(all.matches("`Peer::other_").count(), 35);
}
