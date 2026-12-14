use std::fs;
use std::path::Path;
use std::process::Command;

use ael_testkit::TestRepo;
use serde_json::Value;

const SALES: &str = r#"import ael
import ael.impl
import ael.ref
import packs.data as data

ael.Component("sales") { title = "Sales", statement = "Manage customer orders." }
ael.Interface("signup") { title = "Signup", statement = "Accept registrations.", mechanism = "api" }
ael.Operation(ref.component("sales"), "register") {
    title = "Register customer"
    statement = "Create a customer."
}
ael.State(ref.component("sales"), "customers") {
    title = "Customer records"
    statement = "Keep registered customers."
    form = "store"
}
impl.Bind(ref.component("sales")) { owns = [impl.glob("src/**")] }

data.Entity("customer") {
    title = "Customer"
    statement = "A party that purchases products."
    owner = ref.component("sales")
}
data.Entity("order") { title = "Order", statement = "A purchase committed by a customer." }
data.Relationship("purchases") {
    from = data.entity("customer")
    to = data.entity("order")
    cardinality = "one_to_many"
    key = "customer_id"
}
data.Representation("request") {
    entity = data.entity("customer")
    layer = "wire"
    format = "json"
    source = impl.symbol("CustomerRequest", file = "src/api.ts")
    renames = {display_name = "displayName"}
    omissions = ["id"]
}
data.Representation("domain") {
    entity = data.entity("customer")
    layer = "domain"
    format = "in_memory"
    source = impl.symbol("Customer", file = "src/lib.rs")
}
data.Representation("row") {
    entity = data.entity("customer")
    layer = "storage"
    format = "sql"
    source = impl.symbol("CustomerRow", file = "src/lib.rs")
}
data.Bind(ref.interface("signup")) { inputs = [data.repr("request")] }
data.Bind(ref.component("sales").operation("register")) {
    inputs = [data.repr("request")]
    outputs = [data.repr("domain"), data.entity("order")]
}
data.Bind(ref.component("sales").state("customers")) { inputs = [data.repr("row")] }
"#;

fn sales_repo() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("sales", &["data"])
        .spec("sales.k", SALES)
        .write("src/api.ts", "export interface CustomerRequest { displayName?: string; }")
        .write("src/lib.rs", "pub struct Customer { pub id: u64, display_name: Option<String> }\npub struct CustomerRow { id: i64, display_name: String }");
    repo
}

fn run(repo: &TestRepo, args: &[&str], code: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_ael"))
        .current_dir(repo.root())
        .env("AEL_NO_DAEMON", "1")
        .env("XDG_CACHE_HOME", repo.path(".cache"))
        .env_remove("AEL_BASE")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn customer_representations_link_architecture_to_source() {
    let repo = sales_repo();
    run(&repo, &["check"], 0);
    let query = |schema: &str, filters: &[&str]| {
        let mut args = vec!["query", schema, "--jsonl"];
        args.extend_from_slice(filters);
        run(&repo, &args, 0)
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>()
    };
    let relationships = query("data.Relationship", &[]);
    assert_eq!(relationships[0]["fields"]["cardinality"], "one_to_many");
    let bindings = query("data.Bind", &["--target", "interface.signup"]);
    assert_eq!(bindings[0]["fields"]["inputs"][0]["id"], "request");
    for binding in query("data.Bind", &[]) {
        let line = binding["loc"]["line"].as_u64().unwrap() as usize;
        assert!(
            SALES
                .lines()
                .nth(line - 1)
                .unwrap()
                .starts_with("data.Bind(")
        );
    }
    assert!(run(&repo, &["inspect", "interface.signup"], 0).contains("data.Bind"));
    assert!(run(&repo, &["contract", "src/lib.rs"], 0).contains("customer"));

    let records = query("data.Representation", &[]);
    assert_eq!(records.len(), 3);
    for record in records {
        let anchor = &record["fields"]["source"];
        let path = Path::new(anchor["file"].as_str().unwrap());
        let source = fs::read_to_string(repo.root().join(path)).unwrap();
        let symbol = anchor["name"].as_str().unwrap();
        let fields = ael_ast::extract_type_fields(path, &source, symbol).unwrap();
        let expected = match symbol {
            "CustomerRequest" => vec![("displayName", "string")],
            "Customer" => vec![("id", "u64"), ("display_name", "Option<String>")],
            "CustomerRow" => vec![("id", "i64"), ("display_name", "String")],
            _ => panic!("unexpected symbol {symbol}"),
        };
        assert_eq!(
            fields.iter().map(|f| (f.name, f.ty)).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn data_references_resolve_in_their_own_namespace() {
    let repo = sales_repo();
    repo.spec(
        "bad.k",
        r#"import ael.ref
import packs.data as data
data.Bind(ref.interface("missing")) {
    inputs = [data.entity("row"), data.repr("customer")]
}
"#,
    );
    let report: Value = serde_json::from_str(&run(&repo, &["check", "--json"], 1)).unwrap();
    assert_eq!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["rule"] == "spec/unresolved-ref")
            .count(),
        3,
        "{report}"
    );
}
