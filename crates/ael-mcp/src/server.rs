//! Stateful AEL MCP server built on `rmcp`.

use std::sync::{Arc, Mutex};

use ael_engine::{
    CheckReport, ContextOptions, DiffReport, EditContractBatch, Engine, EngineConfig, EngineError,
    EngineResult, HistoryBatch, MapReport, RepoScan, ShowQuery, SpecPath, doc_reference,
};
use ael_model::Rule;
use anyhow::{Context, Result};
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, tool::ToolCallContext, wrapper::Parameters},
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
        GetPromptRequestParams, GetPromptResponse, Implementation, JsonObject, ListPromptsResult,
        ListResourceTemplatesResult, ListResourcesResult, PaginatedRequestParams,
        ReadResourceRequestParams, ReadResourceResponse, ServerCapabilities, ServerConfig,
    },
    service::RequestContext,
    tool, tool_handler, tool_router,
};
use serde::Serialize;

use crate::params::{
    CheckParams, ContractParams, DeleteSpecParams, DiffParams, DocParams, HistoryParams,
    InspectAction, InspectParams, LockParams, OutputFormat, ScanParams, WriteSpecParams,
};
use crate::prompts::{WorkflowPrompt, list_prompts};
use crate::resources::{
    WorkspaceResource, list_resource_templates, list_resources, markdown_resource, read_resource,
};

const ARCHITECT_ONLY_TOOLS: &[&str] = &["ael_write_spec", "ael_delete_spec", "ael_lock"];

fn text_result(outcome: EngineResult<String>) -> CallToolResult {
    match outcome {
        Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
        Err(err) => tool_error(err),
    }
}

fn tool_error(err: EngineError) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(render_engine_error(err))])
}

fn tool_output_schema<T: schemars::JsonSchema>() -> Arc<JsonObject> {
    let serde_json::Value::Object(schema) = ael_engine::schema::json_schema_for::<T>() else {
        unreachable!("structured AEL tool results have object schemas");
    };
    Arc::new(schema)
}

fn render_engine_error(err: EngineError) -> String {
    match err {
        EngineError::MissingCorpus => "error [missing_corpus]: no `.ael/` here yet: call `ael_scan` and read `ael://doc/authoring`; an architect creates `.ael/` with `ael init --from-scan`".to_string(),
        EngineError::UnknownTopic(topic) => format!(
            "error [invalid_input]: unknown doc topic `{topic}`; read `ael://doc` for available topics"
        ),
        err => {
            let code = err.code();
            let chain = anyhow::Error::from(err);
            format!("error [{code}]: {chain:#}")
        }
    }
}

fn format_report<T: Serialize>(
    format: OutputFormat,
    value: &T,
    render_human: impl FnOnce(&T) -> String,
) -> EngineResult<String> {
    match format {
        OutputFormat::Json => {
            serde_json::to_string_pretty(value).map_err(|err| EngineError::Io(err.into()))
        }
        OutputFormat::Markdown => Ok(render_human(value)),
    }
}

fn structured_report<T: Serialize>(
    format: OutputFormat,
    report: &T,
    is_error: bool,
    render_human: impl FnOnce(&T) -> String,
) -> EngineResult<CallToolResult> {
    let content = vec![ContentBlock::text(format_report(
        format,
        report,
        render_human,
    )?)];
    let structured = serde_json::to_value(report)
        .context("serializing structured tool output")
        .map_err(EngineError::Io)?;
    let mut result = if is_error {
        CallToolResult::error(content)
    } else {
        CallToolResult::success(content)
    };
    result.structured_content = Some(structured);
    Ok(result)
}

/// MCP server backed by a warm, stateful `Arc<Mutex<Engine>>`. `.ael/` is read-only unless the
/// server runs as architect.
#[derive(Clone)]
pub struct McpServer {
    engine: Arc<Mutex<Engine>>,
    config: EngineConfig,
    architect: bool,
    tool_router: ToolRouter<Self>,
}

impl std::fmt::Debug for McpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpServer")
            .field("config", &self.config)
            .field("architect", &self.architect)
            .finish_non_exhaustive()
    }
}

impl McpServer {
    /// Construct a new [`McpServer`] wrapping a fresh [`Engine`] for `config`. `architect`
    /// exposes the spec-writing tools and lets `ael_check` accept `.ael/` changes.
    ///
    /// # Errors
    /// Returns an error if `config.repo_root` cannot be resolved by [`Engine::new`].
    pub fn new(config: EngineConfig, architect: bool) -> Result<Self> {
        let engine = Engine::new(config)?;
        Self::from_engine(Arc::new(Mutex::new(engine)), architect)
    }

    /// Construct an [`McpServer`] from an existing shared [`Engine`] handle, reading the
    /// authoritative [`EngineConfig`] directly from the engine so base revisions never drift
    /// out of sync.
    ///
    /// # Errors
    /// Returns an error if the engine mutex is poisoned.
    pub fn from_engine(engine: Arc<Mutex<Engine>>, architect: bool) -> Result<Self> {
        let config = engine
            .lock()
            .map_err(|_| anyhow::anyhow!("AEL engine mutex poisoned"))?
            .config()
            .clone();
        let tool_router = Self::build_tool_router(architect);
        Ok(Self {
            engine,
            config,
            architect,
            tool_router,
        })
    }

    fn build_tool_router(architect: bool) -> ToolRouter<Self> {
        let mut router = Self::read_tool_router();
        if architect {
            router += Self::architect_tool_router();
        }
        router
    }

    async fn run_tool<F>(&self, f: F) -> CallToolResult
    where
        F: FnOnce(&mut Engine) -> EngineResult<String> + Send + 'static,
    {
        text_result(self.run_engine(f).await)
    }

    async fn run_structured_tool<T, F>(&self, f: F) -> CallToolResult
    where
        T: Serialize + schemars::JsonSchema + Send + 'static,
        F: FnOnce(&mut Engine) -> EngineResult<T> + Send + 'static,
    {
        self.run_engine(f)
            .await
            .and_then(|value| {
                serde_json::to_value(value)
                    .context("serializing structured tool output")
                    .map_err(EngineError::Io)
            })
            .map_or_else(tool_error, CallToolResult::structured)
    }

    async fn run_engine<T, F>(&self, f: F) -> EngineResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Engine) -> EngineResult<T> + Send + 'static,
    {
        let engine = Arc::clone(&self.engine);
        tokio::task::spawn_blocking(move || {
            let mut guard = engine
                .lock()
                .map_err(|_| EngineError::Io(anyhow::anyhow!("AEL engine mutex poisoned")))?;
            f(&mut guard)
        })
        .await
        .map_err(|err| {
            EngineError::Io(
                anyhow::Error::from(err)
                    .context("blocking AEL engine task panicked or was cancelled"),
            )
        })?
    }
}

#[tool_router(router = read_tool_router)]
impl McpServer {
    #[tool(
        name = "ael_map",
        output_schema = tool_output_schema::<MapReport>(),
        description = "Read the system map: components, what each owns and must not depend on, and the system-wide rules.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn ael_map(&self) -> CallToolResult {
        self.run_structured_tool(|engine| engine.map()).await
    }

    #[tool(
        name = "ael_contract",
        output_schema = tool_output_schema::<EditContractBatch>(),
        description = "Get the edit contract of each existing or prospective repo-relative file: owner, rules, locked code and the verifiers to run after editing.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn ael_contract(&self, Parameters(params): Parameters<ContractParams>) -> CallToolResult {
        self.run_structured_tool(move |engine| engine.edit_contracts(&params.paths))
            .await
    }

    #[tool(
        name = "ael_history",
        output_schema = tool_output_schema::<HistoryBatch>(),
        description = "Get the decisions, assumptions, active changes and Git commits of each target entity.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn ael_history(&self, Parameters(params): Parameters<HistoryParams>) -> CallToolResult {
        self.run_structured_tool(move |engine| {
            engine.history_batch(&params.targets, params.commits)
        })
        .await
    }

    #[tool(
        name = "ael_inspect",
        description = "Expand entity ids from the map or a contract into their neighborhood (rules, owners, anchors, verifiers); `kind` lists every entity of one kind.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn ael_inspect(&self, Parameters(params): Parameters<InspectParams>) -> CallToolResult {
        let (action, format) = match <(InspectAction, OutputFormat)>::try_from(params) {
            Ok(parsed) => parsed,
            Err(err) => return tool_error(err),
        };

        self.run_tool(move |engine| match action {
            InspectAction::ByKind(kind) => {
                let report = engine.show(&ShowQuery::ByKind(kind))?;
                format_report(format, &report, |r| r.render_markdown())
            }
            InspectAction::Context(targets) => {
                let envelope = engine.context(&targets, &ContextOptions::default())?;
                format_report(format, &envelope, |e| e.render_markdown())
            }
        })
        .await
    }

    #[tool(
        name = "ael_check",
        output_schema = tool_output_schema::<CheckReport>(),
        description = "Check the code against `.ael/`: boundaries, anchors, verifiers, and lock. A `.ael/` change against the base fails unless the server runs with `--architect`.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn ael_check(&self, Parameters(params): Parameters<CheckParams>) -> CallToolResult {
        let format = params.format;
        let opts = match params.into_options(self.architect) {
            Ok(opts) => opts,
            Err(err) => return tool_error(err),
        };

        self.run_engine(move |engine| {
            let report = engine.check(&opts)?;
            structured_report(format, &report, !report.passed(), CheckReport::render_text)
        })
        .await
        .unwrap_or_else(tool_error)
    }

    #[tool(
        name = "ael_diff",
        output_schema = tool_output_schema::<DiffReport>(),
        description = "Compare two revisions (or working tree): structural breaks, drift blockers, and `review required` contract text and locked changes.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn ael_diff(&self, Parameters(params): Parameters<DiffParams>) -> CallToolResult {
        let (base, head) = match params.resolve_revs(&self.config.base_or_head()) {
            Ok(revs) => revs,
            Err(err) => return tool_error(err),
        };
        let fail_on_breaking = params.fail_on_breaking;
        let format = params.format;

        self.run_engine(move |engine| {
            let report = engine.diff(&base, &head)?;
            let is_error = fail_on_breaking && report.has_breaking_changes();
            structured_report(format, &report, is_error, |r| {
                r.render_markdown_with_gate(fail_on_breaking)
            })
        })
        .await
        .unwrap_or_else(tool_error)
    }

    #[tool(
        name = "ael_scan",
        output_schema = tool_output_schema::<RepoScan>(),
        description = "Map source clusters, imports, ownership (when `.ael/` exists), and detected tests. Works without `.ael/`.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn ael_scan(&self, Parameters(params): Parameters<ScanParams>) -> CallToolResult {
        let include_symbols = params.symbols;
        let path_prefix = params.path;
        let include_internal = params.internal;
        let format = params.format;

        self.run_engine(move |engine| {
            let scan = engine.scan_with_options(path_prefix.as_deref(), include_internal)?;
            let payload = if include_symbols {
                scan
            } else {
                scan.without_symbols()
            };
            let text = if format == OutputFormat::Json {
                serde_json::to_string(&payload).map_err(|err| EngineError::Io(err.into()))?
            } else {
                format_report(format, &payload, |s| {
                    s.render_markdown_scoped(include_symbols, path_prefix.as_deref())
                })?
            };
            let structured = serde_json::to_value(&payload)
                .context("serializing RepoScan")
                .map_err(EngineError::Io)?;
            let mut res = CallToolResult::structured(structured);
            res.content = vec![ContentBlock::text(text)];
            Ok(res)
        })
        .await
        .unwrap_or_else(tool_error)
    }

    #[tool(
        name = "ael_doc",
        description = "Offline docs. Omit `topics` for the index, or pass guides, `schema`, `rules`, `languages`, or schema/rule names.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn ael_doc(&self, Parameters(params): Parameters<DocParams>) -> CallToolResult {
        text_result(
            doc_reference(&params.topics, params.full)
                .and_then(|report| format_report(params.format, &report, |r| r.render_markdown())),
        )
    }
}

#[tool_router(router = architect_tool_router)]
impl McpServer {
    #[tool(
        name = "ael_write_spec",
        description = "Architect only: write a `.k` file inside `.ael/` (outside `.ael/.gen/`).",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn ael_write_spec(
        &self,
        Parameters(params): Parameters<WriteSpecParams>,
    ) -> CallToolResult {
        let path = match SpecPath::parse(&params.path) {
            Ok(p) => p,
            Err(err) => return tool_error(err),
        };
        let content = params.content;

        self.run_tool(move |engine| {
            let outcome = engine.write_spec(&path, &content)?;
            serde_json::to_string_pretty(&outcome).map_err(|err| EngineError::Io(err.into()))
        })
        .await
    }

    #[tool(
        name = "ael_delete_spec",
        description = "Architect only: delete a `.k` file inside `.ael/` (e.g. a finished `changes/<slug>.k`).",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn ael_delete_spec(
        &self,
        Parameters(params): Parameters<DeleteSpecParams>,
    ) -> CallToolResult {
        let path = match SpecPath::parse(&params.path) {
            Ok(p) => p,
            Err(err) => return tool_error(err),
        };

        self.run_tool(move |engine| {
            let outcome = engine.delete_spec(&path)?;
            serde_json::to_string_pretty(&outcome).map_err(|err| EngineError::Io(err.into()))
        })
        .await
    }

    #[tool(
        name = "ael_lock",
        description = "Architect only: refresh `.ael/ael.lock` (signatures, verifiers, labels) and list what changed.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn ael_lock(&self, Parameters(params): Parameters<LockParams>) -> CallToolResult {
        let format = params.format;
        self.run_tool(move |engine| {
            let report = engine.lock()?;
            format_report(format, &report, |r| r.render_text())
        })
        .await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .build(),
        )
        .with_server_info(Implementation::new("ael", env!("CARGO_PKG_VERSION")))
        .with_instructions(INSTRUCTIONS)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        if !self.architect && ARCHITECT_ONLY_TOOLS.contains(&request.name.as_ref()) {
            return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "{}: tool `{}` is not available. `.ael/` is read-only. An architect starts the server with `ael mcp --architect` to edit the spec.",
                Rule::ModelReadonlySpec,
                request.name
            ))])
            .into());
        }

        let tcc = ToolCallContext::new(self, request, context);
        self.tool_router.call(tcc).await
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        Ok(ListResourcesResult::with_all_items(list_resources()))
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        Ok(ListResourceTemplatesResult::with_all_items(
            list_resource_templates(),
        ))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let uri = &request.uri;
        let Some(resource) = WorkspaceResource::from_uri(uri)? else {
            return read_resource(uri).map(Into::into);
        };
        let text = self
            .run_engine(move |engine| resource.render(engine))
            .await
            .map_err(|err| match err {
                EngineError::InvalidInput(_)
                | EngineError::FileNotFound(_)
                | EngineError::MissingCorpus => McpError::resource_not_found(
                    format!("failed to read `{uri}`: {}", render_engine_error(err)),
                    None,
                ),
                _ => McpError::internal_error(render_engine_error(err), None),
            })?;
        Ok(markdown_resource(uri, text).into())
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, McpError> {
        Ok(ListPromptsResult::with_all_items(list_prompts(
            self.architect,
        )))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, McpError> {
        let prompt = WorkflowPrompt::parse(&request, self.architect)?;
        self.run_engine(move |engine| prompt.render(engine))
            .await
            .map(Into::into)
            .map_err(|err| match err {
                EngineError::InvalidInput(_) => {
                    McpError::invalid_params(render_engine_error(err), None)
                }
                _ => McpError::internal_error(render_engine_error(err), None),
            })
    }
}

/// Serve AEL MCP requests over standard input/output until the client disconnects.
///
/// # Errors
/// Returns an error if initializing the engine, starting the stdio service, or driving the server
/// task fails.
pub async fn serve_stdio(config: EngineConfig, architect: bool) -> Result<()> {
    let server = McpServer::new(config, architect)?;
    let running = server
        .serve(rmcp::transport::io::stdio())
        .await
        .map_err(|err| anyhow::anyhow!("failed to start AEL MCP stdio server: {err}"))?;
    running
        .waiting()
        .await
        .map_err(|err| anyhow::anyhow!("AEL MCP stdio server exited with error: {err}"))?;
    Ok(())
}

/// Synchronous convenience wrapper that builds a Tokio runtime and runs [`serve_stdio`].
///
/// # Errors
/// Returns an error if runtime construction or [`serve_stdio`] fails.
pub fn serve_stdio_blocking(config: EngineConfig, architect: bool) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("building Tokio runtime for AEL MCP server")?;
    runtime.block_on(serve_stdio(config, architect))
}

const INSTRUCTIONS: &str = "AEL checks this repository's code against the architecture spec in `.ael/`.\nStart with `ael_map`: components, what each owns and must not depend on, and the system-wide rules.\nBefore you edit a file, call `ael_contract` with its path and follow the contract.\nTo expand an id, call `ael_inspect`. For decisions and Git history, call `ael_history`.\nBefore you finish, call `ael_check`.\nDocs: `ael_doc` or `ael://doc[/{+topic}]`.";
