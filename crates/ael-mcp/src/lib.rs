//! MCP server for AEL built on `rmcp`.
//!
//! Wraps a warm, stateful [`ael_engine::Engine`] behind `Arc<Mutex<Engine>>` and dispatches
//! all synchronous KCL, Tree-sitter, and Git work onto Tokio's blocking thread pool via
//! `tokio::task::spawn_blocking`.
//!
//! - By default `.ael/` is read-only (`model/readonly-spec`): `ael_write_spec`,
//!   `ael_delete_spec`, and `ael_lock` are hidden from `tools/list` and rejected with a clear
//!   `model/readonly-spec` error if invoked directly, and `ael_check` fails on any `.ael/` change
//!   against [`ael_engine::EngineConfig::base`] when the base contains `.ael/`.
//! - `ael mcp --architect` enables the scoped `.ael/**/*.k` authoring tools and the
//!   `author_spec` workflow prompt, and `ael_check` accepts `.ael/` changes.
//! - Every server reads live architecture, scan, and edit contract resources alongside
//!   `ael://doc[/{+topic}]`. Native prompts build edit plans and reviews from live reports.

pub mod params;
mod prompts;
mod resources;
pub mod server;

pub use crate::server::{McpServer, serve_stdio, serve_stdio_blocking};
