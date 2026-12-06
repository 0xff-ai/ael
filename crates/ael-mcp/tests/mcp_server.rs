use std::sync::{Arc, Mutex};

use ael_engine::history::HistoryBatchItem;
use ael_engine::{
    DiffTarget, EditContractBatch, EditContractItem, Engine, EngineConfig, GitRev, HistoryBatch,
    MapReport,
};
use ael_mcp::McpServer;
use ael_testkit::TestRepo;
use rmcp::ServiceExt;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};

const SAMPLE_SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core service component." }
ael.Invariant("deterministic") {
    title = "Fixture", statement = "Core operations are deterministic."
    scope = [ref.component("core")]
}
ael.Decision("single_crate") {
    title = "Fixture", statement = "Keep core logic in src/lib.rs"
    rationale = "Minimizes indirection for initial service layout."
    governs = [ref.component("core")]
}
ael.Operation(ref.component("core"), "run") {
    title = "Fixture", statement = "Execute primary service logic."
    preserves = [ref.invariant("deterministic")]
}
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("run")) {
    code = [
        impl.file("src/lib.rs")
        impl.symbol("run_service", file = "src/lib.rs")
    ]
}
impl.Bind(ref.invariant("deterministic")) {
    verified_by = [
        impl.file("tests/core_test.rs")
        impl.symbol("test_deterministic", file = "tests/core_test.rs")
    ]
}
"#;

const EXTRA_K: &str = r#"import ael
ael.Assumption("mcp_added") {
    title = "Fixture", statement = "Added through MCP architect write_spec."
    if_broken = "Must update spec."
}
"#;

fn sample_repo() -> TestRepo {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", SAMPLE_SYSTEM_K)
        .write(
            "src/lib.rs",
            "pub fn run_service(input: i32) -> i32 {\n    input + 1\n}\n",
        )
        .write(
            "tests/core_test.rs",
            "#[test]\nfn test_deterministic() {\n    assert_eq!(1 + 1, 2);\n}\n",
        );
    repo.commit("initial AEL corpus");
    repo
}

struct McpTestClient {
    reader: BufReader<ReadHalf<DuplexStream>>,
    writer: WriteHalf<DuplexStream>,
    next_id: u64,
    server_task: tokio::task::JoinHandle<()>,
}

impl McpTestClient {
    async fn spawn(server: McpServer) -> Self {
        let (client_stream, server_stream) = tokio::io::duplex(256 * 1024);
        let server_task = tokio::spawn(async move {
            let running = server.serve(server_stream).await.expect("MCP server init");
            let _ = running.waiting().await;
        });
        let (read_half, write_half) = tokio::io::split(client_stream);
        Self {
            reader: BufReader::new(read_half),
            writer: write_half,
            next_id: 1,
            server_task,
        }
    }

    async fn spawn_default(repo: &TestRepo) -> Self {
        let server = McpServer::new(EngineConfig::new(repo.root()), false).unwrap();
        let mut client = Self::spawn(server).await;
        client.initialize().await;
        client
    }

    async fn send_raw(&mut self, msg: &Value) {
        let mut line = serde_json::to_string(msg).unwrap();
        line.push('\n');
        self.writer.write_all(line.as_bytes()).await.unwrap();
        self.writer.flush().await.unwrap();
    }

    async fn request(&mut self, method: &str, params: Option<Value>) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let mut req = json!({ "jsonrpc": "2.0", "id": id, "method": method });
        if let Some(p) = params {
            req["params"] = p;
        }
        self.send_raw(&req).await;
        let mut line = String::new();
        assert!(self.reader.read_line(&mut line).await.unwrap() > 0, "EOF");
        let resp: Value = serde_json::from_str(&line).expect("valid JSON-RPC");
        assert_eq!(resp["id"], json!(id), "id mismatch: {resp}");
        resp
    }

    async fn initialize(&mut self) -> Value {
        let params = json!({
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": { "name": "ael-mcp-test", "version": "0.1.0" }
        });
        let resp = self.request("initialize", Some(params)).await;
        assert!(resp.get("error").is_none(), "initialize failed: {resp}");
        assert_eq!(resp["result"]["protocolVersion"], "2025-11-25", "{resp}");
        let notif = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        self.send_raw(&notif).await;
        resp["result"].clone()
    }

    async fn list_tool_names(&mut self) -> Vec<String> {
        let resp = self.request("tools/list", None).await;
        assert!(resp.get("error").is_none(), "tools/list failed: {resp}");
        resp["result"]["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    }

    async fn call_tool(&mut self, name: &str, arguments: Value) -> (String, bool) {
        let params = json!({ "name": name, "arguments": arguments });
        let resp = self.request("tools/call", Some(params)).await;
        assert!(resp.get("error").is_none(), "`{name}` error: {resp}");
        let result = &resp["result"];
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        (text, result["isError"].as_bool().unwrap_or(false))
    }

    async fn call_structured_tool(&mut self, params: Value) -> Value {
        let resp = self.request("tools/call", Some(params)).await;
        assert!(resp.get("error").is_none(), "{resp}");
        let result = &resp["result"];
        assert_ne!(result["isError"], true, "{resp}");
        assert!(result["structuredContent"].is_object(), "{resp}");
        result["structuredContent"].clone()
    }

    async fn run_tool_table(&mut self, cases: &[(&str, Value, bool, &str)]) {
        for (tool, args, is_error, must_contain) in cases {
            let (text, err) = self.call_tool(tool, args.clone()).await;
            assert_eq!(err, *is_error, "`{tool}`({args}) isError={err}: {text}");
            assert!(
                text.contains(must_contain),
                "`{tool}` missing `{must_contain}`:\n{text}"
            );
        }
    }

    async fn run_resource_table(&mut self, cases: &[(&str, bool, &str)]) {
        for (uri, is_error, must_contain) in cases {
            let resp = self
                .request("resources/read", Some(json!({ "uri": uri })))
                .await;
            if *is_error {
                assert_eq!(resp["error"]["code"], json!(-32002), "`{uri}`: {resp}");
            } else {
                assert!(resp.get("error").is_none(), "read `{uri}` failed: {resp}");
                let text = resp["result"]["contents"][0]["text"]
                    .as_str()
                    .expect("text");
                assert!(
                    text.contains(must_contain),
                    "`{uri}` missing `{must_contain}`:\n{text}"
                );
            }
        }
    }

    async fn shutdown(self) {
        drop(self.writer);
        drop(self.reader);
        let _ = self.server_task.await;
    }
}

#[tokio::test]
async fn code_mode_tools_advertise_object_output_schemas() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let resp = client.request("tools/list", None).await;
    assert!(resp.get("error").is_none(), "{resp}");
    let tools = resp["result"]["tools"].as_array().expect("tools array");
    for (name, dto) in [
        ("ael_map", "MapReport"),
        ("ael_contract", "EditContractBatch"),
        ("ael_history", "HistoryBatch"),
    ] {
        let tool = tools
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("missing tool {name}"));
        let schema = &tool["outputSchema"];
        assert_eq!(schema["additionalProperties"], false, "{name}");
        assert_eq!(
            schema,
            &ael_engine::schema::schema_by_name(dto).unwrap(),
            "{name}"
        );
    }

    client.shutdown().await;
}

#[tokio::test]
async fn code_mode_tools_return_missing_corpus_as_tool_error() {
    let repo = TestRepo::new();
    let mut client = McpTestClient::spawn_default(&repo).await;

    for (name, arguments) in [
        ("ael_map", json!({})),
        ("ael_contract", json!({"paths": ["src/lib.rs"]})),
        ("ael_history", json!({"targets": ["component.core"]})),
    ] {
        let (text, is_error) = client.call_tool(name, arguments).await;
        assert!(
            is_error && text.contains("missing_corpus"),
            "{name}: {text}"
        );
    }

    client.shutdown().await;
}

#[tokio::test]
async fn map_returns_structured_system_map() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let content = client
        .call_structured_tool(json!({ "name": "ael_map" }))
        .await;
    let map: MapReport = serde_json::from_value(content).unwrap();
    assert_eq!(map.components[0].id, "core");
    assert_eq!(map.components[0].statement, "Core service component.");

    client.shutdown().await;
}

#[tokio::test]
async fn contract_returns_structured_contracts_for_existing_and_prospective_paths() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let content = client
        .call_structured_tool(json!({
            "name": "ael_contract",
            "arguments": { "paths": ["src/lib.rs", "src/prospective.rs"] }
        }))
        .await;
    let batch: EditContractBatch = serde_json::from_value(content).unwrap();
    let [
        EditContractItem::Ok {
            file: existing,
            contract: existing_contract,
        },
        EditContractItem::Ok {
            file: prospective,
            contract: prospective_contract,
        },
    ] = batch.items.as_slice()
    else {
        panic!("expected two successful contracts: {batch:?}");
    };
    assert_eq!(existing, "src/lib.rs");
    assert!(existing_contract.exists);
    assert_eq!(prospective, "src/prospective.rs");
    assert!(!prospective_contract.exists);

    client.shutdown().await;
}

#[tokio::test]
async fn history_returns_structured_history_batch_with_default_commit_limit() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let content = client
        .call_structured_tool(json!({
            "name": "ael_history",
            "arguments": { "targets": ["component.core"] }
        }))
        .await;
    let batch: HistoryBatch = serde_json::from_value(content).unwrap();
    let [HistoryBatchItem::Ok { target, history }] = batch.items.as_slice() else {
        panic!("expected one successful history item: {batch:?}");
    };
    assert_eq!(target, "component.core");
    assert_eq!(history.entity.to_string(), "component.core");

    client.shutdown().await;
}

#[tokio::test]
async fn instructions_name_the_map_contract_and_check_loop() {
    let repo = sample_repo();
    let server = McpServer::new(EngineConfig::new(repo.root()), false).unwrap();
    let mut client = McpTestClient::spawn(server).await;

    let init = client.initialize().await;
    let instructions = init["instructions"].as_str().expect("instructions");
    let map = instructions.find("`ael_map`").expect(instructions);
    let contract = instructions.find("`ael_contract`").expect(instructions);
    let check = instructions.find("`ael_check`").expect(instructions);
    assert!(map < contract && contract < check, "{instructions}");
    for retired in ["brief", "card", "System Map", "L0", "L1"] {
        assert!(!instructions.contains(retired), "{retired}: {instructions}");
    }

    client.shutdown().await;
}

#[tokio::test]
async fn inspect_takes_only_targets_kind_and_format() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let resp = client.request("tools/list", None).await;
    let tools = resp["result"]["tools"].as_array().expect("tools array");
    let inspect = tools
        .iter()
        .find(|tool| tool["name"] == "ael_inspect")
        .expect("ael_inspect");
    let mut properties: Vec<&str> = inspect["inputSchema"]["properties"]
        .as_object()
        .expect("properties")
        .keys()
        .map(String::as_str)
        .collect();
    properties.sort_unstable();
    assert_eq!(properties, ["format", "kind", "targets"]);

    client.shutdown().await;
}

#[tokio::test]
async fn inspect_without_targets_or_kind_points_to_the_map() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let (text, is_error) = client.call_tool("ael_inspect", json!({})).await;
    assert!(is_error, "{text}");
    assert!(
        text.contains("[invalid_input]") && text.contains("`ael_map`"),
        "{text}"
    );

    client.shutdown().await;
}

#[tokio::test]
async fn inspect_renders_the_context_of_its_targets() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let (text, is_error) = client
        .call_tool("ael_inspect", json!({ "targets": ["component.core"] }))
        .await;
    assert!(!is_error, "{text}");
    assert!(text.starts_with("# Context: component.core"), "{text}");
    assert!(text.contains("invariant.deterministic"), "{text}");

    client.shutdown().await;
}

#[tokio::test]
async fn history_rejects_the_removed_commit_limit_aliases() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    for alias in ["commit_limit", "limit"] {
        let mut arguments = json!({ "targets": ["component.core"] });
        arguments[alias] = json!(5);
        let (text, is_error) = client.call_tool("ael_history", arguments).await;
        assert!(
            is_error && text.contains("unknown field"),
            "{alias}: {text}"
        );
    }

    client.shutdown().await;
}

#[tokio::test]
async fn format_rejects_the_removed_text_alias() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let (text, is_error) = client
        .call_tool("ael_doc", json!({ "format": "text" }))
        .await;
    assert!(
        is_error && text.contains("unknown variant `text`"),
        "{text}"
    );

    client.shutdown().await;
}

#[tokio::test]
async fn retired_tool_and_resource_names_are_gone() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let names = client.list_tool_names().await;
    assert!(!names.iter().any(|name| name == "ael_brief"), "{names:?}");
    let resp = client
        .request("resources/read", Some(json!({ "uri": "ael://card" })))
        .await;
    assert_eq!(resp["error"]["code"], json!(-32002), "{resp}");
    let resp = client
        .request("resources/read", Some(json!({ "uri": "ael://map" })))
        .await;
    let text = resp["result"]["contents"][0]["text"]
        .as_str()
        .expect("text");
    assert!(text.starts_with("# System map: "), "{text}");

    client.shutdown().await;
}

#[tokio::test]
async fn json_scan_without_symbols_returns_a_compact_path_scoped_summary() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let (text, is_error) = client
        .call_tool("ael_scan", json!({ "format": "json", "symbols": false }))
        .await;
    assert!(!is_error, "{text}");
    let scan: Value = serde_json::from_str(&text).unwrap();
    assert!(scan.get("modules").is_none(), "{text}");
    assert!(scan.get("tests").is_none(), "{text}");
    let clusters = scan["clusters"].as_array().expect("clusters array");
    assert!(clusters.iter().any(|cluster| cluster["directory"] == "src"));
    assert!(!text.contains('\n'), "{text}");

    let (text, is_error) = client
        .call_tool(
            "ael_scan",
            json!({ "format": "json", "symbols": false, "path": "tests" }),
        )
        .await;
    assert!(!is_error, "{text}");
    let scan: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(scan["clusters"], json!([]));

    client.shutdown().await;
}

#[tokio::test]
async fn default_server_hides_authoring_tools_and_enforces_readonly_spec() {
    let repo = sample_repo();
    let server = McpServer::new(EngineConfig::new(repo.root()), false).unwrap();
    let mut client = McpTestClient::spawn(server).await;

    let init = client.initialize().await;
    assert_eq!(init["serverInfo"]["name"], "ael");
    let instructions = init["instructions"].as_str().expect("instructions");
    assert!(instructions.contains("ael_inspect"));
    assert!(instructions.contains("ael_doc"));
    assert!(instructions.contains("ael://doc[/{+topic}]"));

    assert_eq!(
        client.list_tool_names().await,
        [
            "ael_check",
            "ael_contract",
            "ael_diff",
            "ael_doc",
            "ael_history",
            "ael_inspect",
            "ael_map",
            "ael_scan"
        ]
    );

    // Direct calls to hidden authoring tools fail with model/readonly-spec and leave disk untouched.
    let write_extra = json!({ "path": "extra.k", "content": EXTRA_K });
    let del_system = json!({ "path": "system.k" });
    client
        .run_tool_table(&[
            ("ael_lock", json!({}), true, "model/readonly-spec"),
            (
                "ael_lock",
                json!({ "check": true }),
                true,
                "model/readonly-spec",
            ),
            ("ael_write_spec", write_extra, true, "model/readonly-spec"),
            ("ael_delete_spec", del_system, true, "model/readonly-spec"),
        ])
        .await;
    assert!(!repo.path(".ael/ael.lock").exists());
    assert!(!repo.path(".ael/extra.k").exists());
    assert!(repo.path(".ael/system.k").exists());

    // Clean check succeeds against HEAD and reports no role.
    let (clean_json, err) = client.call_tool("ael_check", json!({})).await;
    assert!(!err, "clean check should pass: {clean_json}");
    let clean: Value = serde_json::from_str(&clean_json).unwrap();
    assert!(clean.get("role").is_none(), "{clean}");
    assert_eq!(clean["status"], "evaluated");

    // An unaccepted `.ael/` edit triggers model/readonly-spec; callers cannot opt out.
    repo.spec("extra.k", EXTRA_K);
    client
        .run_tool_table(&[
            (
                "ael_check",
                json!({ "format": "json" }),
                true,
                "\"rule\": \"model/readonly-spec\"",
            ),
            (
                "ael_check",
                json!({ "readonly_spec": false }),
                true,
                "readonly_spec",
            ),
            ("ael_check", json!({ "yes": true }), true, "yes"),
        ])
        .await;

    client.shutdown().await;
}

#[tokio::test]
async fn architect_check_accepts_spec_changes_and_keeps_other_errors() {
    let repo = sample_repo();
    repo.spec("extra.k", EXTRA_K);
    let server = McpServer::new(EngineConfig::new(repo.root()), true).unwrap();
    let mut client = McpTestClient::spawn(server).await;
    client.initialize().await;

    let (text, is_error) = client
        .call_tool("ael_check", json!({ "format": "json" }))
        .await;
    assert!(!is_error, "{text}");
    assert!(!text.contains("model/readonly-spec"), "{text}");

    repo.write("loose/new.rs", "pub fn new() {}\n");
    let (text, is_error) = client
        .call_tool("ael_check", json!({ "format": "json" }))
        .await;
    assert!(is_error && text.contains("bind/unowned-file"), "{text}");
    assert!(!text.contains("model/readonly-spec"), "{text}");
    client.shutdown().await;
}

#[tokio::test]
async fn architect_server_end_to_end_tools_resources_and_authoring() {
    let repo = sample_repo();
    let server = McpServer::new(EngineConfig::new(repo.root()), true).unwrap();
    let mut client = McpTestClient::spawn(server).await;

    let init = client.initialize().await;
    let instructions = init["instructions"].as_str().expect("instructions");
    assert!(instructions.contains("ael_inspect"));
    assert!(instructions.contains("ael_doc"));
    assert!(instructions.contains("ael://doc[/{+topic}]"));

    assert_eq!(
        client.list_tool_names().await,
        [
            "ael_check",
            "ael_contract",
            "ael_delete_spec",
            "ael_diff",
            "ael_doc",
            "ael_history",
            "ael_inspect",
            "ael_lock",
            "ael_map",
            "ael_scan",
            "ael_write_spec",
        ]
    );

    // Static resources + unified RFC 6570 resource template.
    let resources_resp = client.request("resources/list", None).await;
    assert!(resources_resp.get("error").is_none(), "{resources_resp}");
    let resource_uris: Vec<&str> = resources_resp["result"]["resources"]
        .as_array()
        .expect("resources array")
        .iter()
        .filter_map(|r| r["uri"].as_str())
        .collect();
    assert_eq!(
        resource_uris,
        [
            "ael://doc",
            "ael://doc/overview",
            "ael://doc/authoring",
            "ael://doc/workflow",
            "ael://doc/kcl.mod",
            "ael://doc/schema",
            "ael://doc/rules",
            "ael://map",
            "ael://scan",
        ]
    );

    let templates_resp = client.request("resources/templates/list", None).await;
    assert!(templates_resp.get("error").is_none(), "{templates_resp}");
    let template_uris: Vec<&str> = templates_resp["result"]["resourceTemplates"]
        .as_array()
        .expect("resourceTemplates array")
        .iter()
        .filter_map(|t| t["uriTemplate"].as_str())
        .collect();
    assert_eq!(
        template_uris,
        ["ael://doc/{+topic}", "ael://contract/{+path}"]
    );

    // Unified resource read/error table (including %2F and malformed percent-escapes).
    client
        .run_resource_table(&[
            ("ael://doc", false, "`kcl.mod`"),
            ("ael://doc/overview", false, "AEL"),
            ("ael://doc/kcl.mod", false, "[ael]"),
            ("ael://doc/schema", false, "Component"),
            ("ael://doc/rules", false, "drift/invariant-changed"),
            ("ael://doc/Component", false, "Component["),
            ("ael://doc/security/taint", false, "security/taint"),
            ("ael://doc/security%2Ftaint", false, "security/taint"),
            (
                "ael://doc/drift/verifier-modified",
                false,
                "drift/verifier-modified",
            ),
            (
                "ael://doc/drift%2Fverifier-modified",
                false,
                "drift/verifier-modified",
            ),
            ("ael://doc/", true, ""),
            ("ael://doc/does-not-exist", true, ""),
            ("ael://doc/security%ZZtaint", true, ""),
            ("ael://doc/security%2", true, ""),
            ("ael://guide/overview", true, ""),
            ("ael://schema/Component", true, ""),
            ("ael://rules/security/taint", true, ""),
            ("ael://unknown/thing", true, ""),
        ])
        .await;

    // Declarative tool-call table: ael_doc, ael_inspect (kind, context, conflicts), ael_contract
    // (test path), ael_history, ael_check, ael_scan, and ael_write_spec.
    let j = json!({ "format": "json" });
    let doc_variadic = json!({ "topics": ["Component", "impl.Bind", "kcl.mod"] });
    let doc_rules_json = json!({ "topics": ["rules"], "full": true, "format": "json" });
    let doc_unknown = json!({ "topics": ["does-not-exist"] });
    let inspect_kind = json!({ "kind": "component", "format": "json" });
    let inspect_conflict = json!({ "targets": ["component.core"], "kind": "component" });
    let inspect_ctx = json!({
        "targets": ["operation.core::run"],
        "format": "json"
    });
    let contract_test_path = json!({ "paths": ["tests/core_test.rs"] });
    let history = json!({ "targets": ["component.core"], "commits": 5 });
    let write_args = json!({ "path": "extra.k", "content": EXTRA_K });
    client
        .run_tool_table(&[
            ("ael_doc", json!({}), false, "# AEL documentation"),
            ("ael_doc", doc_variadic, false, "[ael]"),
            ("ael_doc", doc_rules_json, false, "\"sections\""),
            ("ael_doc", doc_unknown, true, "[invalid_input]"),
            ("ael_inspect", j.clone(), true, "call `ael_map`"),
            ("ael_inspect", inspect_kind, false, "\"by_kind\""),
            ("ael_inspect", inspect_conflict, true, "cannot be combined"),
            ("ael_inspect", inspect_ctx, false, "run_service"),
            (
                "ael_contract",
                contract_test_path,
                false,
                "invariant.deterministic",
            ),
            ("ael_history", history, false, "\"id\":\"core\""),
            ("ael_check", j.clone(), false, "\"status\": \"evaluated\""),
            ("ael_scan", j.clone(), false, "\"clusters\""),
            ("ael_write_spec", write_args, false, "\"written\""),
        ])
        .await;
    assert!(repo.path(".ael/extra.k").is_file());

    // Warm cache refresh, diff (including gate banner), accepted spec change, error codes,
    // delete, and the lock (missing -> needs-lock warning -> ael_lock -> signature drift).
    let inspect_added = json!({ "targets": ["assumption.mcp_added"] });
    let diff_args = json!({ "base": "HEAD", "format": "json" });
    let diff_gate = json!({ "base": "HEAD", "fail_on_breaking": true });
    let accepted_args = json!({ "base": "HEAD", "format": "json" });
    let escape_args = json!({ "path": "../escape.k", "content": "bad" });
    let missing_history = json!({ "targets": ["component.nonexistent"] });
    let del_args = json!({ "path": "extra.k" });
    let inspect_deleted = json!({ "targets": ["assumption.mcp_added"], "format": "json" });
    let strict_check = json!({ "strict": true, "format": "json" });
    client
        .run_tool_table(&[
            ("ael_inspect", inspect_added, false, "assumption.mcp_added"),
            ("ael_diff", diff_args, false, "mcp_added"),
            ("ael_diff", diff_gate, false, "**Gate:** PASS"),
            ("ael_check", accepted_args, false, "\"evaluated\""),
            ("ael_write_spec", escape_args, true, "[invalid_input]"),
            ("ael_history", missing_history, false, "unknown_target"),
            ("ael_delete_spec", del_args, false, "\"deleted\""),
            ("ael_inspect", inspect_deleted, false, "\"entities\": []"),
            ("ael_check", strict_check.clone(), true, "drift/needs-lock"),
        ])
        .await;
    assert!(!repo.path(".ael/extra.k").exists());
    assert!(
        !repo.path(".ael/ael.lock").exists(),
        "`ael_check` must not write `.ael/ael.lock`"
    );

    client
        .run_tool_table(&[
            ("ael_lock", j, false, ".ael/ael.lock"),
            (
                "ael_inspect",
                json!({ "targets": ["operation.core::run"] }),
                false,
                "[LOCKED: signature]",
            ),
            (
                "ael_inspect",
                json!({ "targets": ["invariant.deterministic"] }),
                false,
                "[LOCKED: verifier]",
            ),
        ])
        .await;
    assert!(repo.path(".ael/ael.lock").is_file());
    let (text, _) = client.call_tool("ael_check", strict_check.clone()).await;
    assert!(!text.contains("drift/needs-lock"), "{text}");

    // Mutate an anchored signature: `ael_check` fails on it without rewriting the lock.
    let lock_before = std::fs::read_to_string(repo.path(".ael/ael.lock")).unwrap();
    repo.write(
        "src/lib.rs",
        "pub fn run_service(input: i32, extra: i32) -> i32 {\n    input + extra\n}\n",
    );
    client
        .run_tool_table(&[("ael_check", strict_check, true, "drift/signature-changed")])
        .await;
    let lock_after = std::fs::read_to_string(repo.path(".ael/ael.lock")).unwrap();
    assert_eq!(
        lock_before, lock_after,
        "`ael_check` must leave `.ael/ael.lock` untouched"
    );

    client.shutdown().await;
}

#[tokio::test]
async fn warm_session_caching_persists_across_consecutive_tool_calls() {
    let repo = sample_repo();
    let config = EngineConfig::new(repo.root());
    let engine = Arc::new(Mutex::new(Engine::new(config).unwrap()));
    assert!(engine.lock().unwrap().cached_workspace().is_none());
    assert!(engine.lock().unwrap().cached_index().is_none());

    let server = McpServer::from_engine(Arc::clone(&engine), true).unwrap();
    let mut client = McpTestClient::spawn(server).await;
    client.initialize().await;

    assert!(!client.call_tool("ael_map", json!({})).await.1);
    {
        let guard = engine.lock().unwrap();
        assert!(guard.cached_workspace().is_some());
        assert!(
            guard.cached_index().is_none(),
            "`ael_map` should not eagerly build SymbolIndex"
        );
    }

    assert!(
        !client
            .call_tool("ael_contract", json!({ "paths": ["src/lib.rs"] }))
            .await
            .1
    );
    {
        let mut guard = engine.lock().unwrap();
        assert!(guard.cached_workspace().is_some());
        assert!(guard.cached_index().is_some());
        assert!(
            !guard.refresh_if_stale().unwrap().any_reloaded(),
            "consecutive call on unchanged repo should hit warm cache"
        );
    }

    assert!(
        !client
            .call_tool("ael_diff", json!({ "base": "HEAD" }))
            .await
            .1
    );
    assert!(
        engine.lock().unwrap().cached_git_entries() > 0,
        "ael_diff should populate warm Git revision cache"
    );

    client.shutdown().await;
}

#[tokio::test]
async fn unknown_doc_topic_returns_mcp_hint() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;

    let (unknown_tool, is_err) = client
        .call_tool("ael_doc", json!({ "topics": ["does-not-exist"] }))
        .await;
    assert!(is_err, "unknown topic must return isError=true");
    assert_eq!(
        unknown_tool,
        "error [invalid_input]: unknown doc topic `does-not-exist`; read `ael://doc` for available topics"
    );

    let unknown_res = client
        .request(
            "resources/read",
            Some(json!({ "uri": "ael://doc/does-not-exist" })),
        )
        .await;
    let res_msg = unknown_res["error"]["message"]
        .as_str()
        .expect("resource error message");
    assert!(
        res_msg.contains("read `ael://doc` for available topics"),
        "unexpected resource error message: {res_msg}"
    );

    client.shutdown().await;
}

#[tokio::test]
async fn frontier_workspace_resources_read_live_markdown_and_reject_invalid_paths() {
    let repo = sample_repo();
    let mut client = McpTestClient::spawn_default(&repo).await;
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    let resources = client.request("resources/list", None).await;
    for uri in ["ael://map", "ael://scan"] {
        let items = resources["result"]["resources"].as_array().unwrap();
        assert!(
            items
                .iter()
                .any(|item| item["uri"] == uri && item["mimeType"] == "text/markdown"),
            "{resources}"
        );
    }
    let templates = client.request("resources/templates/list", None).await;
    assert!(
        templates["result"]["resourceTemplates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["uriTemplate"] == "ael://contract/{+path}"
                && item["mimeType"] == "text/markdown"),
        "{templates}"
    );

    let path = "src/café #%.rs";
    repo.write(path, "pub fn encoded_path() {}\n");
    let outside = tempfile::tempdir().unwrap();
    let outside_file = outside.path().join("outside.rs");
    std::fs::write(&outside_file, "pub fn outside() {}\n").unwrap();
    std::os::unix::fs::symlink(outside_file, repo.path("src/outside.rs")).unwrap();
    let read = |uri| Some(json!({ "uri": uri }));
    for (uri, markdown) in [
        ("ael://map", engine.map().unwrap().render_markdown()),
        ("ael://scan", engine.scan().unwrap().render_markdown()),
        (
            "ael://contract/src/lib.rs",
            engine
                .edit_contracts(&["src/lib.rs".into()])
                .unwrap()
                .render_markdown(),
        ),
        (
            "ael://contract/src%2Fcaf%C3%A9%20%23%25.rs",
            engine
                .edit_contracts(&[path.into()])
                .unwrap()
                .render_markdown(),
        ),
    ] {
        let reply = client.request("resources/read", read(uri)).await;
        assert_eq!(
            reply["result"]["contents"],
            json!([{ "uri": uri, "mimeType": "text/markdown", "text": markdown }]),
            "{reply}"
        );
    }
    client
        .run_resource_table(&[
            ("ael://contract/", true, ""),
            ("ael://contract/src/missing.rs", true, ""),
            ("ael://contract/src/../src/lib.rs", true, ""),
            ("ael://contract/%2e%2e%2fsrc/lib.rs", true, ""),
            ("ael://contract/%2fsrc/lib.rs", true, ""),
            ("ael://contract/src%5C..%5Clib.rs", true, ""),
            ("ael://contract/src/lib.rs%00", true, ""),
            ("ael://contract/src/lib.rs%FF", true, ""),
            ("ael://contract/src/lib.rs%2", true, ""),
            ("ael://contract/src/lib.rs%ZZ", true, ""),
            ("ael://contract/src/outside.rs", true, ""),
        ])
        .await;
    client.shutdown().await;
}

#[tokio::test]
async fn frontier_diff_matches_engine_schema_and_report_in_both_formats() {
    let repo = sample_repo();
    let config = EngineConfig::new(repo.root());
    let mut engine = Engine::new(config.clone()).unwrap();
    let mut client = McpTestClient::spawn(McpServer::new(config, true).unwrap()).await;
    client.initialize().await;

    let response = client.request("tools/list", None).await;
    let tools = response["result"]["tools"].as_array().unwrap();
    let diff = tools
        .iter()
        .find(|tool| tool["name"] == "ael_diff")
        .unwrap();
    let schema = &diff["outputSchema"];
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema,
        &ael_engine::schema::schema_by_name("DiffReport").unwrap()
    );

    repo.spec(
        "system.k",
        r#"import ael
ael.Component("replacement") { title = "Fixture", statement = "Replacement component." }
"#,
    );
    let report = engine.diff(&GitRev::head(), &DiffTarget::Worktree).unwrap();
    assert!(report.has_breaking_changes());
    for (format, gate) in [("json", false), ("markdown", true)] {
        let response = client
            .request(
                "tools/call",
                Some(json!({
                    "name": "ael_diff", "arguments": { "format": format, "fail_on_breaking": gate }
                })),
            )
            .await;
        let result = &response["result"];
        assert_eq!(result["isError"], gate, "{response}");
        assert_eq!(
            result["structuredContent"],
            serde_json::to_value(&report).unwrap(),
            "{response}"
        );
        let text = result["content"][0]["text"].as_str().unwrap();
        if format == "json" {
            assert_eq!(
                serde_json::from_str::<Value>(text).unwrap(),
                result["structuredContent"]
            );
        } else {
            assert_eq!(text, report.render_markdown_with_gate(gate));
        }
    }
    client.shutdown().await;
}

#[tokio::test]
async fn frontier_check_only_new_filters_output_and_preserves_full_verdict() {
    let mut repo = sample_repo();
    repo.write("loose/old.rs", "pub fn old() {}\n");
    repo.commit("pre-existing unowned source");
    let mut client = McpTestClient::spawn_default(&repo).await;

    let tools = client.request("tools/list", None).await;
    let check = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "ael_check")
        .unwrap();
    for flag in ["only_new", "base"] {
        let schema = &check["inputSchema"];
        assert!(schema["properties"][flag].is_object(), "{schema}");
        assert!(
            !schema["required"]
                .as_array()
                .is_some_and(|required| required.contains(&json!(flag)))
        );
    }

    let response = client
        .request(
            "tools/call",
            Some(json!({
                "name": "ael_check", "arguments": { "only_new": true }
            })),
        )
        .await;
    assert_eq!(response["result"]["isError"], true, "{response}");
    assert_eq!(
        response["result"]["structuredContent"]["diagnostics"],
        json!([]),
        "{response}"
    );

    repo.write("loose/new.rs", "pub fn new() {}\n");
    for (args, files) in [
        (json!({}), vec!["loose/new.rs", "loose/old.rs"]),
        (json!({ "only_new": true }), vec!["loose/new.rs"]),
        (
            json!({ "only_new": true, "base": "HEAD~1" }),
            vec!["loose/new.rs", "loose/old.rs"],
        ),
    ] {
        let response = client
            .request(
                "tools/call",
                Some(json!({ "name": "ael_check", "arguments": args })),
            )
            .await;
        let result = &response["result"];
        assert_eq!(result["isError"], true, "{response}");
        let mut actual: Vec<_> = result["structuredContent"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|diag| diag["rule"] == "bind/unowned-file")
            .map(|diag| diag["loc"]["file"].as_str().unwrap())
            .collect();
        actual.sort_unstable();
        assert_eq!(actual, files, "{response}");
    }
    client.shutdown().await;
}

#[tokio::test]
async fn frontier_prompts_discover_and_render_live_workflows_with_and_without_architect() {
    let mut repo = sample_repo();
    repo.spec("extra.k", EXTRA_K);
    repo.commit("add authoring context");
    repo.write("loose/new.rs", "pub fn new() {}\n");

    for architect in [false, true] {
        let config = EngineConfig::new(repo.root());
        let mut engine = Engine::new(config.clone()).unwrap();
        let mut client = McpTestClient::spawn(McpServer::new(config, architect).unwrap()).await;
        assert!(client.initialize().await["capabilities"]["prompts"].is_object());

        let reply = client.request("prompts/list", None).await;
        let prompts = reply["result"]["prompts"].as_array().unwrap();
        let mut names: Vec<_> = prompts
            .iter()
            .map(|prompt| prompt["name"].as_str().unwrap())
            .collect();
        names.sort_unstable();
        let expected = if architect {
            vec!["author_spec", "plan_edit", "review_changes"]
        } else {
            vec!["plan_edit", "review_changes"]
        };
        assert_eq!(names, expected);
        for (name, arg, required) in [
            ("plan_edit", "path", true),
            ("review_changes", "base", false),
        ] {
            let prompt = prompts
                .iter()
                .find(|prompt| prompt["name"] == name)
                .unwrap();
            assert_eq!(prompt["arguments"][0]["name"], arg);
            assert_eq!(prompt["arguments"][0]["required"], required);
        }

        let plan = client
            .request(
                "prompts/get",
                Some(json!({
                    "name": "plan_edit", "arguments": { "path": "src/lib.rs" }
                })),
            )
            .await;
        let text = prompt_text(&plan);
        let map = engine.map().unwrap().render_markdown();
        let contract = engine
            .edit_contracts(&["src/lib.rs".into()])
            .unwrap()
            .render_markdown();
        assert!(
            text.contains(map.trim_end()) && text.contains(contract.trim_end()),
            "{text}"
        );
        for args in [
            json!({}),
            json!({ "path": 12 }),
            json!({ "path": "../lib.rs" }),
        ] {
            let invalid = client
                .request(
                    "prompts/get",
                    Some(json!({ "name": "plan_edit", "arguments": args })),
                )
                .await;
            assert_eq!(invalid["error"]["code"], -32602, "{invalid}");
        }

        for (params, rev) in [
            (json!({ "name": "review_changes" }), GitRev::head()),
            (
                json!({ "name": "review_changes", "arguments": { "base": "HEAD~1" } }),
                GitRev::parse("HEAD~1").unwrap(),
            ),
        ] {
            let review = client.request("prompts/get", Some(params)).await;
            let text = prompt_text(&review);
            let diff = engine
                .diff(&rev, &DiffTarget::Worktree)
                .unwrap()
                .render_markdown_with_gate(false);
            assert!(text.contains(diff.trim_end()), "{text}");
            assert!(
                text.contains("bind/unowned-file") && text.contains("loose/new.rs"),
                "{text}"
            );
        }

        let author = client
            .request("prompts/get", Some(json!({ "name": "author_spec" })))
            .await;
        if architect {
            let scan = engine.scan().unwrap().render_markdown();
            let guide = ael_engine::doc_reference(&["authoring".into()], false)
                .unwrap()
                .render_markdown();
            let text = prompt_text(&author);
            assert!(
                text.contains(scan.trim_end()) && text.contains(guide.trim_end()),
                "{text}"
            );
        } else {
            assert_eq!(author["error"]["code"], -32602, "{author}");
            let message = author["error"]["message"].as_str().unwrap();
            assert!(
                message.contains("model/readonly-spec") && message.contains("ael mcp --architect"),
                "{author}"
            );
        }
        client.shutdown().await;
    }
}

fn prompt_text(reply: &Value) -> &str {
    let message = &reply["result"]["messages"][0];
    assert_eq!(message["role"], "user", "{reply}");
    assert_eq!(message["content"]["type"], "text", "{reply}");
    message["content"]["text"].as_str().unwrap()
}
