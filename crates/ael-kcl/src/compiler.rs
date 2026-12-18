//! 3-pass KCL workspace compiler producing a typed [`ael_model::Workspace`], plus `ael init`
//! workspace scaffolding.
//!
//! - **Pass 1**: Parse `.ael/ext/**/*.k` and live `.k` files with `kcl-parser`, enforce
//!   `spec/import-isolation`, resolve repo-local extension subclasses, discover entities,
//!   detect `id` collisions, and materialize `.gen/ael` and `.gen/packs`.
//! - **Pass 2**: Evaluate live entity directories via `kcl-runner` (`ael_live_bundle` collecting
//!   `ael.Entity.instances(True)`, `impl.Bind.instances(True)`, and enabled pack bindings) and
//!   decode into typed [`ael_model`] values.
//! - **Pass 3**: Separately evaluate `.ael/changes/*.k` (`change.Change.instances(True)`), then
//!   build [`Graph::build_with_overlays`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ael_model::{
    Change, Diagnostic, Entity, EntityKey, Graph, ImplBinding, PackId, Rule, SecurityBinding,
    Severity, SourceLoc, Workspace,
};
use anyhow::{Context, Result, anyhow, bail};
use fs_err as fs;
use kcl_ast::ast::{ExternalPkg, Stmt};
use kcl_error::{Diagnostic as KclDiagnostic, Level as KclLevel, RenderedError};
use kcl_parser::{ParseSession, load_program, parse_file_with_global_session};
use kcl_runner::{ExecProgramArgs, exec_program, execute};
use serde_json::Value;

use crate::KclError;
use crate::cache::Snapshot;
use crate::codegen::{KCL_EDITION, materialize_ontology, materialize_packs, prune_gen_dir};
use crate::discovery::{DiscoveredEntity, SchemaHierarchy};
use crate::isolation::KCL_STDLIB_PACKAGES;
use crate::layout::{
    KclManifest, ParsedBatch, ParsedModule, PreparedWorkspace, WorkspaceLayout, ensure_gen_dir,
    reject_if_symlink, write_if_changed,
};

/// Report returned by [`init_workspace_with_ignores`] describing scaffolded files and enabled packs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitReport {
    pub ael_dir: PathBuf,
    pub package_name: String,
    pub created_files: Vec<PathBuf>,
    pub packs: Vec<PackId>,
}

/// Scaffold a fresh `.ael/` workspace (`kcl.mod`, `.gitignore`, and `.gen/` packages) under
/// `repo_root`, optionally writing deduplicated sorted `[ael] ignore` globs alongside `[ael] packs`,
/// and refusing cleanly to overwrite an existing `.ael/kcl.mod`.
///
/// # Errors
/// Returns an error if `.ael/kcl.mod` already exists or if creating files/directories fails.
pub fn init_workspace_with_ignores(
    repo_root: &Path,
    name: Option<&str>,
    packs: &[PackId],
    ignores: &[String],
) -> Result<InitReport> {
    let configured = ignores.iter().any(|glob| !glob.trim().is_empty());
    init_workspace(repo_root, name, packs, configured.then_some(ignores))
}

/// Scaffold a workspace. Pass an explicit ignore list, even if empty, to expose
/// the setting in the generated manifest.
///
/// # Errors
/// Returns an error on an existing manifest or if workspace creation fails.
pub fn init_workspace(
    repo_root: &Path,
    name: Option<&str>,
    packs: &[PackId],
    ignores: Option<&[String]>,
) -> Result<InitReport> {
    let ael_dir = repo_root.join(".ael");
    reject_if_symlink(&ael_dir)?;
    let manifest_path = ael_dir.join("kcl.mod");
    if manifest_path.exists() {
        return Err(KclError::InitConflict(manifest_path).into());
    }

    fs::create_dir_all(&ael_dir)?;

    let raw_name = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| infer_package_name(repo_root), str::to_owned);
    let package_name = sanitize_kcl_pkg_name(&raw_name);

    let enabled_packs: BTreeSet<PackId> = packs.iter().copied().collect();
    let ordered_packs: Vec<PackId> = enabled_packs.iter().copied().collect();
    let ordered_ignores: Vec<String> = ignores
        .unwrap_or_default()
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let manifest = manifest_text(
        &package_name,
        &ordered_packs,
        ignores.map(|_| ordered_ignores.as_slice()),
    );

    fs::write(&manifest_path, &manifest)?;
    let mut created_files = vec![manifest_path];

    let gitignore_path = ael_dir.join(".gitignore");
    if !gitignore_path.exists() {
        fs::write(&gitignore_path, ".gen/\n")?;
        created_files.push(gitignore_path);
    }

    // Materialize `.gen/` packages immediately so editors/KCL CLI have autocomplete right away.
    let gen_dir = ensure_gen_dir(&ael_dir)?;
    prune_gen_dir(&gen_dir, &enabled_packs, true, true)?;
    let gen_ael = gen_dir.join("ael");
    let gen_packs = gen_dir.join("packs");
    materialize_ontology(&gen_ael)?;
    let canonical_ael = gen_ael.canonicalize().unwrap_or(gen_ael);
    materialize_packs(&gen_packs, &canonical_ael, &enabled_packs)?;

    Ok(InitReport {
        ael_dir,
        package_name,
        created_files,
        packs: ordered_packs,
    })
}

/// Render the `.ael/kcl.mod` text that `ael init` writes. `ael doc kcl.mod` prints the same
/// template. Callers pass `packs` and `ignores` already sorted and deduplicated.
#[must_use]
pub fn render_manifest(package_name: &str, packs: &[PackId], ignores: &[String]) -> String {
    manifest_text(package_name, packs, Some(ignores))
}

fn manifest_text(package_name: &str, packs: &[PackId], ignores: Option<&[String]>) -> String {
    let mut manifest = format!(
        "[package]\nname = \"{package_name}\"\nedition = \"{KCL_EDITION}\"\nversion = \"0.1.0\"\n\n[dependencies]\nael = {{ path = \".gen/ael\" }}\npacks = {{ path = \".gen/packs\" }}\n"
    );
    if !packs.is_empty() || ignores.is_some() {
        manifest.push_str("\n[ael]\n");
        if !packs.is_empty() {
            let quoted: Vec<String> = packs
                .iter()
                .map(|p| toml::Value::String(p.to_string()).to_string())
                .collect();
            let _ = writeln!(manifest, "packs = [{}]", quoted.join(", "));
        }
        if let Some(ignores) = ignores {
            manifest.push_str("# Repository-relative globs excluded from source indexing.\n");
            let quoted: Vec<String> = ignores
                .iter()
                .map(|ig| toml::Value::String(ig.clone()).to_string())
                .collect();
            let _ = writeln!(manifest, "ignore = [{}]", quoted.join(", "));
        }
    }
    manifest
}

fn infer_package_name(repo_root: &Path) -> String {
    if let Some(name) = infer_name_from_toml(repo_root, "Cargo.toml", "package")
        .or_else(|| infer_name_from_package_json(repo_root))
        .or_else(|| infer_name_from_go_mod(repo_root))
        .or_else(|| infer_name_from_toml(repo_root, "pyproject.toml", "project"))
        .or_else(|| infer_name_from_mix(repo_root))
    {
        return name;
    }

    if let Some(dir_name) = repo_root
        .canonicalize()
        .ok()
        .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(str::to_owned))
        .filter(|s| !s.trim().is_empty())
    {
        return dir_name;
    }

    "app".to_owned()
}

/// Read `[<table>] name` from a TOML manifest such as `Cargo.toml` or `pyproject.toml`.
fn infer_name_from_toml(repo_root: &Path, file: &str, table: &str) -> Option<String> {
    let text = fs::read_to_string(repo_root.join(file)).ok()?;
    let manifest: toml::Table = toml::from_str(&text).ok()?;
    let name = manifest.get(table)?.get("name")?.as_str()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn infer_name_from_package_json(repo_root: &Path) -> Option<String> {
    let text = fs::read_to_string(repo_root.join("package.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let raw = value.get("name")?.as_str()?.trim();
    let stripped = if let Some(rest) = raw.strip_prefix('@') {
        rest.split_once('/').map_or(raw, |(_, pkg)| pkg).trim()
    } else {
        raw
    };
    (!stripped.is_empty()).then(|| stripped.to_owned())
}

/// Read the `app: :name` atom from a `mix.exs` project function, ignoring comments and strings.
fn infer_name_from_mix(repo_root: &Path) -> Option<String> {
    let text = fs::read_to_string(repo_root.join("mix.exs")).ok()?;
    let stripped = strip_elixir_comments_and_strings(&text);
    let attributes = mix_attributes(&stripped);
    let bytes = stripped.as_bytes();
    let mut rest = stripped.as_str();
    let mut offset = 0usize;
    while let Some(pos) = rest.find("app:") {
        let absolute = offset + pos;
        let boundary_ok = absolute == 0
            || bytes[absolute - 1].is_ascii_alphanumeric()
                && !matches!(bytes[absolute - 1], b'_' | b'?' | b'!')
            || !(bytes[absolute - 1].is_ascii_alphanumeric()
                || matches!(bytes[absolute - 1], b'_' | b'?' | b'!'));
        if boundary_ok {
            let tail = stripped[absolute + "app:".len()..].trim_start();
            if let Some(name) = mix_value_name(tail, &attributes) {
                return Some(name);
            }
        }
        rest = &rest[pos + "app:".len()..];
        offset = absolute + "app:".len();
    }
    None
}

fn mix_value_name(value: &str, attributes: &BTreeMap<String, String>) -> Option<String> {
    if let Some(atom) = value.strip_prefix(':') {
        return parse_elixir_atom(atom);
    }
    if let Some(attr) = value.strip_prefix('@') {
        let end = attr
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | '?' | '!')))
            .unwrap_or(attr.len());
        if end > 0 {
            return attributes.get(&attr[..end]).cloned();
        }
    }
    None
}

fn mix_attributes(source: &str) -> BTreeMap<String, String> {
    let mut attributes = BTreeMap::new();
    let bytes = source.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] != b'@' {
            index += 1;
            continue;
        }
        let start = index + 1;
        let Some(name) = parse_elixir_ident(&source[start..]) else {
            index += 1;
            continue;
        };
        let after_name = start + name.len();
        let tail = source[after_name..].trim_start();
        if let Some(atom) = tail.strip_prefix(':')
            && let Some(value) = parse_elixir_atom(atom)
        {
            attributes.insert(name, value);
        }
        index = after_name;
    }
    attributes
}

fn parse_elixir_atom(raw: &str) -> Option<String> {
    let end = raw
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | '?' | '!')))
        .unwrap_or(raw.len());
    let name = &raw[..end];
    name.chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        .then(|| name.to_owned())
}

fn parse_elixir_ident(raw: &str) -> Option<String> {
    let end = raw
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | '?' | '!')))
        .unwrap_or(raw.len());
    let name = &raw[..end];
    name.chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        .then(|| name.to_owned())
}

fn strip_elixir_comments_and_strings(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len());
    let mut index = 0usize;
    while index < chars.len() {
        match chars[index] {
            '#' => {
                while index < chars.len() && chars[index] != '\n' {
                    index += 1;
                }
            }
            '"' | '\'' => {
                let quote = chars[index];
                let triple = index + 2 < chars.len()
                    && chars[index + 1] == quote
                    && chars[index + 2] == quote;
                if triple {
                    index += 3;
                    while index + 2 < chars.len()
                        && !(chars[index] == quote
                            && chars[index + 1] == quote
                            && chars[index + 2] == quote)
                    {
                        if chars[index] == '\n' {
                            out.push('\n');
                        }
                        index += 1;
                    }
                    index = (index + 3).min(chars.len());
                } else {
                    index += 1;
                    while index < chars.len() {
                        let current = chars[index];
                        if current == '\\' {
                            index = (index + 2).min(chars.len());
                            continue;
                        }
                        if current == quote {
                            index += 1;
                            break;
                        }
                        if current == '\n' {
                            out.push('\n');
                        }
                        index += 1;
                    }
                }
            }
            ch => {
                out.push(ch);
                index += 1;
            }
        }
    }
    out
}

fn infer_name_from_go_mod(repo_root: &Path) -> Option<String> {
    let text = fs::read_to_string(repo_root.join("go.mod")).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("module")
            .filter(|r| r.starts_with(char::is_whitespace))
        else {
            continue;
        };
        let without_comment = rest.split("//").next().unwrap_or("").trim();
        let unquoted = without_comment
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| {
                without_comment
                    .strip_prefix('`')
                    .and_then(|s| s.strip_suffix('`'))
            })
            .unwrap_or(without_comment)
            .trim()
            .trim_end_matches('/');
        let unquoted = unquoted
            .rsplit_once('/')
            .filter(|(_, suffix)| {
                suffix.strip_prefix('v').is_some_and(|digits| {
                    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
                })
            })
            .map_or(unquoted, |(path, _)| path);
        if let Some(seg) = unquoted.rsplit('/').next().filter(|s| !s.is_empty()) {
            return Some(seg.to_owned());
        }
    }
    None
}

fn sanitize_kcl_pkg_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == '-' || ch == '.' || ch == ' ') && !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_owned();
    if trimmed.is_empty() || trimmed.as_bytes()[0].is_ascii_digit() {
        format!("ael_{trimmed}").trim_end_matches('_').to_owned()
    } else {
        trimmed
    }
}

/// Load a repository's `.ael/` workspace using the 3-pass pipeline.
///
/// # Errors
/// Returns an error if KCL parsing, dependency materialization, change decoding, or entity
/// evaluation fails or the default compilation deadline expires.
pub fn load_workspace(repo_root: &Path) -> Result<Workspace> {
    load_workspace_from_ael_dir(&repo_root.join(".ael"))
}

/// Load a repository's `.ael/` workspace within `timeout`, which includes waiting for a worker
/// slot. Zero runs inline. A timed-out embedded evaluator keeps its slot until it finishes or
/// the process exits.
///
/// # Errors
/// Returns an error if workspace compilation fails, or [`KclError::CompileTimeout`]
/// if `timeout` expires before the result is available.
pub fn load_workspace_with_timeout(repo_root: &Path, timeout: Duration) -> Result<Workspace> {
    crate::timeout::load(&repo_root.join(".ael"), timeout)
}

/// Compile an `.ael/` directory end-to-end into a [`Workspace`] within `AEL_KCL_TIMEOUT_MS`
/// (30 seconds by default). Portable workspaces reuse a persistent cache unless `AEL_NO_CACHE=1`.
///
/// # Errors
/// Returns an error if workspace compilation fails, or [`KclError::CompileTimeout`]
/// if the wall-clock budget expires before the result is available.
pub fn load_workspace_from_ael_dir(ael_dir: &Path) -> Result<Workspace> {
    crate::timeout::load(ael_dir, crate::timeout::default_timeout())
}

/// Load optional custom `[ael] ignore` globs from `<ael_dir>/kcl.mod` (empty when absent).
///
/// # Errors
/// Returns an error if `kcl.mod` exists but cannot be read or parsed as TOML.
pub fn load_ignore_patterns(ael_dir: &Path) -> Result<Vec<String>> {
    Ok(KclManifest::load(ael_dir)?.ael.ignore)
}

/// Report whether `ael_dir` holds at least one authored `.k` file outside `.gen/` and `.git/`.
///
/// Uses the same discovery as compilation, so `false` here means compilation fails with
/// [`KclError::EmptyWorkspace`].
///
/// # Errors
/// Returns an error if `ael_dir` is a symlink, cannot be resolved or walked, contains a symlink
/// outside `.gen/` and `.git/`, or `kcl.mod` is invalid TOML.
pub fn has_authored_files(ael_dir: &Path) -> Result<bool> {
    Ok(!WorkspaceLayout::discover(ael_dir)?.is_empty())
}

#[derive(Debug, Default)]
struct LiveEvalBundle {
    entities: Vec<Value>,
    impl_binds: Vec<(Value, SourceLoc)>,
    security_binds: Vec<(Value, SourceLoc)>,
}

struct CompiledDeclarations {
    entities: Vec<Entity>,
    impl_binds: Vec<ImplBinding>,
    security_binds: Vec<SecurityBinding>,
}

const LIVE_BUNDLE_SELECTOR: &str = "ael_live_bundle";
const CHANGES_SELECTOR: &str = "ael_changes";

impl WorkspaceLayout {
    /// Compile this discovered workspace end-to-end through the 3-pass KCL pipeline.
    pub(crate) fn compile(self, snapshot: Option<Snapshot<'_>>) -> Result<Workspace> {
        if self.is_empty() {
            return Err(KclError::EmptyWorkspace {
                ael_dir: self.ael_dir,
            }
            .into());
        }

        // Validate configured packs before Pass 1 so unknown pack names fail fast without
        // mutating `.gen/`.
        let _ = self.manifest.enabled_packs()?;

        // Pass 1: Parse `.ael/ext/**/*.k` + live entity `.k` files once with `kcl-parser`,
        // and separately parse `.ael/changes/**/*.k` so import isolation covers every authored
        // file while keeping `change_files` out of Pass-1 live entity discovery.
        let mut diagnostics = Vec::new();
        let mut live_and_ext = self.parse_kcl_files(&self.ext_files, &mut diagnostics)?;
        let live = self.parse_kcl_files(&self.live_files, &mut diagnostics)?;
        live_and_ext.modules.extend(live.modules);
        live_and_ext.failed_files.extend(live.failed_files);
        let changes = self.parse_kcl_files(&self.change_files, &mut diagnostics)?;

        if let Some(snapshot) = &snapshot {
            let mut explicit = self.manifest.dep_paths();
            if !self.manifest.ael.packs.is_empty() {
                explicit.insert("packs".into(), Path::new(".gen/packs"));
            }
            // Collectors and the embedded ontology import `ael` even in workspaces
            // whose authored modules have no imports.
            anyhow::ensure!(snapshot.vendor_empty || explicit.contains_key("ael"));
            anyhow::ensure!(
                !live_and_ext
                    .modules
                    .iter()
                    .chain(&changes.modules)
                    .any(|parsed| { uses_ambient_kcl(parsed, &explicit, snapshot.vendor_empty) }),
                "non-portable KCL import"
            );
        }

        self.check_import_isolation(&live_and_ext.modules, &mut diagnostics);
        self.check_import_isolation(&changes.modules, &mut diagnostics);
        if diagnostics
            .iter()
            .any(|d| d.rule == Rule::SpecImportIsolation)
        {
            let mut ws = Workspace::from_diagnostics(diagnostics);
            relativize_workspace_locs(&mut ws, &self.ael_dir);
            return Ok(ws);
        }

        let hierarchy = SchemaHierarchy::from_modules(&live_and_ext.modules);
        let discovered = hierarchy.discover_entities(&live_and_ext.modules, &mut diagnostics);
        if diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.rule != Rule::SpecSchema)
        {
            let mut ws = Workspace::from_diagnostics(diagnostics);
            relativize_workspace_locs(&mut ws, &self.ael_dir);
            return Ok(ws);
        }

        let entity_by_loc: BTreeMap<SourceLoc, EntityKey> = discovered
            .iter()
            .map(|item| (item.loc.clone(), item.key.clone()))
            .collect();

        let mut failed_live_dirs: BTreeSet<PathBuf> = live_and_ext
            .failed_files
            .iter()
            .filter(|path| self.live_files.contains(path))
            .map(|path| path.parent().unwrap_or(&self.ael_dir).to_path_buf())
            .collect();

        if let Some(snapshot) = &snapshot {
            // Keep the live compiler's editor packages and validation on a miss; skip when
            // `.ael/` is mounted read-only.
            if let Err(err) = snapshot.live.clone().prepare()
                && !is_readonly_io(&err)
            {
                return Err(err);
            }
        }
        let mut prepared = self.prepare()?;
        prepared.portable = snapshot.is_some();

        // Pass 2: Evaluate live entity directories (excluding `.gen/**`, `ext/**`, `changes/**`).
        let bundle =
            prepared.evaluate_live(&entity_by_loc, &mut failed_live_dirs, &mut diagnostics)?;

        let failed_dir_keys: BTreeSet<EntityKey> = if failed_live_dirs.is_empty() {
            BTreeSet::new()
        } else {
            discovered
                .iter()
                .filter(|item| {
                    let dir = item.loc.file.parent().unwrap_or(&prepared.layout.ael_dir);
                    failed_live_dirs.contains(dir)
                })
                .map(|item| item.key.clone())
                .collect()
        };

        let declarations = bundle.decode(discovered)?;

        // Pass 3: Evaluate active change files with `.gen/ael` in scope.
        let active_changes =
            prepared.evaluate_changes(&changes.failed_files, &entity_by_loc, &mut diagnostics)?;

        dedup_schema_diagnostics(&mut diagnostics);

        let mut graph = Graph::build_with_overlays(
            declarations.entities,
            declarations.impl_binds,
            declarations.security_binds,
            prepared.enabled_packs.clone(),
            diagnostics,
        );
        if !failed_dir_keys.is_empty() {
            suppress_cascading_unresolved_refs(&mut graph.diagnostics, &failed_dir_keys);
        }

        let mut ws = Workspace {
            graph,
            active_changes,
            packs: prepared.enabled_packs,
            ignore: prepared.layout.manifest.ael.ignore,
        };
        relativize_workspace_locs(&mut ws, &prepared.layout.ael_dir);
        Ok(ws)
    }

    fn parse_kcl_files(
        &self,
        files: &[PathBuf],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<ParsedBatch> {
        let gen_dir = self.ael_dir.join(".gen");
        let empty_entities = BTreeMap::new();
        let mut modules = Vec::with_capacity(files.len());
        let mut failed_files = BTreeSet::new();
        for file in files {
            let filename = file.to_string_lossy();
            #[expect(
                clippy::arc_with_non_send_sync,
                reason = "kcl_parser::parse_file_with_global_session requires ParseSessionRef"
            )]
            let sess = Arc::new(ParseSession::default());
            let parsed = parse_file_with_global_session(sess.clone(), &filename, None);
            let parse_diags: Vec<KclDiagnostic> =
                sess.1.read().diagnostics.iter().cloned().collect();
            let has_diag_errors =
                !parse_diags.is_empty() || sess.0.diag_handler.has_errors().unwrap_or(false);

            if has_diag_errors {
                let fallback_loc = SourceLoc {
                    file: file.clone(),
                    line: 1,
                };
                let fallback_msg = sess
                    .0
                    .emit_nth_diag_into_string(0)
                    .ok()
                    .flatten()
                    .and_then(Result::ok)
                    .unwrap_or_else(|| format!("KCL syntax error in {}", file.display()));
                diagnostics.extend(kcl_diagnostics_to_ael(
                    &parse_diags,
                    &fallback_msg,
                    &gen_dir,
                    &fallback_loc,
                    &empty_entities,
                ));
                failed_files.insert(file.clone());
                continue;
            }

            let module = parsed.with_context(|| format!("parsing KCL file {}", file.display()))?;
            modules.push(ParsedModule {
                path: file.clone(),
                module,
            });
        }
        Ok(ParsedBatch {
            modules,
            failed_files,
        })
    }
}

fn uses_ambient_kcl(
    parsed: &ParsedModule,
    explicit: &BTreeMap<String, &Path>,
    vendor_empty: bool,
) -> bool {
    parsed.module.body.iter().any(|stmt| {
        let Stmt::Import(import) = &stmt.node else {
            return false;
        };
        let path = import.path.node.as_str();
        let root = path.trim_start_matches('.').split('.').next().unwrap();
        // KCL resolves builtins before its explicit package map. Even `net` has
        // hostname and DNS operations, so its evaluation can vary across invocations.
        matches!(
            root,
            "manifests"
                | "datetime"
                | "yaml"
                | "json"
                | "crypto"
                | "file"
                | "template"
                | "runtime"
                | "net"
                | "kcl_plugin"
        ) || (!vendor_empty
            && !KCL_STDLIB_PACKAGES.contains(&path)
            && (path.starts_with('.') || !explicit.contains_key(root)))
    })
}

enum KclExecOutput {
    Json(String),
    Diagnostics(Vec<Diagnostic>),
}

struct Collection {
    module: &'static str,
    schema: &'static str,
    output: &'static str,
}

const ENTITIES: Collection = Collection {
    module: "ael",
    schema: "ael.Entity",
    output: "entities",
};
const IMPL_BINDS: Collection = Collection {
    module: "ael.impl",
    schema: "impl.Bind",
    output: "impl_binds",
};
const SECURITY_BINDS: Collection = Collection {
    module: "packs.security as security",
    schema: "security.Label",
    output: "security_binds",
};

fn live_collector(packs: &BTreeSet<PackId>) -> String {
    let optional = packs.iter().map(|pack| match pack {
        PackId::Security => SECURITY_BINDS,
    });
    let collections = [ENTITIES, IMPL_BINDS].into_iter().chain(optional);
    let mut imports = String::new();
    let mut bundle = format!("\n{LIVE_BUNDLE_SELECTOR} = {{\n");
    for Collection {
        module,
        schema,
        output,
    } in collections
    {
        let _ = writeln!(imports, "import {module}");
        let _ = writeln!(bundle, "    {output} = {schema}.instances(True)");
    }
    bundle.push_str("}\n");
    imports + &bundle
}

impl PreparedWorkspace {
    fn materialize_live_collector(&self) -> Result<PathBuf> {
        let path = self.gen_dir.join("_collect.k");
        write_if_changed(&path, &live_collector(&self.enabled_packs))?;
        Ok(path)
    }

    fn materialize_changes_collector(&self) -> Result<PathBuf> {
        let path = self.gen_dir.join("_collect_changes.k");
        write_if_changed(
            &path,
            "import ael.change\n\nael_changes = change.Change.instances(True)\n",
        )?;
        Ok(path)
    }

    fn exec_selector(
        &self,
        k_files: &[PathBuf],
        collector_file: &Path,
        selector: &str,
        fallback_loc: &SourceLoc,
        entity_by_loc: &BTreeMap<SourceLoc, EntityKey>,
    ) -> Result<KclExecOutput> {
        let mut k_filename_list: Vec<String> = k_files
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        k_filename_list.push(collector_file.to_string_lossy().into_owned());

        #[cfg_attr(not(target_arch = "wasm32"), expect(unused_mut))]
        let mut external_pkgs: Vec<ExternalPkg> = self
            .deps
            .iter()
            .map(|(pkg_name, pkg_path)| ExternalPkg {
                pkg_name: pkg_name.clone(),
                pkg_path: pkg_path.to_string_lossy().into_owned(),
            })
            .collect();
        #[cfg(target_arch = "wasm32")]
        if !self.layout.ext_files.is_empty() && !self.deps.contains_key("ext") {
            external_pkgs.push(ExternalPkg {
                pkg_name: "ext".to_owned(),
                pkg_path: self
                    .layout
                    .ael_dir
                    .join("ext")
                    .to_string_lossy()
                    .into_owned(),
            });
        }

        let args = ExecProgramArgs {
            work_dir: Some(self.layout.ael_dir.to_string_lossy().into_owned()),
            k_filename_list,
            external_pkgs,
            path_selector: vec![selector.to_string()],
            format: Some("json".to_string()),
            disable_yaml_result: true,
            sort_keys: true,
            ..Default::default()
        };

        #[expect(
            clippy::arc_with_non_send_sync,
            reason = "kcl_runner::exec_program requires ParseSessionRef (Arc<ParseSession>)"
        )]
        let sess = Arc::new(ParseSession::default());
        let result = if self.portable {
            let mut opts = args.get_load_program_options();
            opts.vendor_dirs.clear();
            let paths = args.get_files();
            load_program(sess.clone(), &paths, Some(opts), None)
                .and_then(|loaded| execute(sess, loaded.program, &args))
        } else {
            exec_program(sess, &args)
        };
        match result {
            Ok(exec_res) => {
                if exec_res.err_message.is_empty() {
                    Ok(KclExecOutput::Json(exec_res.json_result))
                } else {
                    Ok(KclExecOutput::Diagnostics(kcl_diagnostics_to_ael(
                        &exec_res.diagnostics,
                        &exec_res.err_message,
                        &self.gen_dir,
                        fallback_loc,
                        entity_by_loc,
                    )))
                }
            }
            Err(err) => {
                if let Some(rendered) = err.downcast_ref::<RenderedError>() {
                    Ok(KclExecOutput::Diagnostics(kcl_diagnostics_to_ael(
                        &rendered.diagnostics,
                        &rendered.message,
                        &self.gen_dir,
                        fallback_loc,
                        entity_by_loc,
                    )))
                } else {
                    Err(err).context("KCL evaluation failed")
                }
            }
        }
    }

    fn evaluate_live(
        &self,
        entity_by_loc: &BTreeMap<SourceLoc, EntityKey>,
        failed_live_dirs: &mut BTreeSet<PathBuf>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<LiveEvalBundle> {
        if self.layout.live_files.is_empty() {
            return Ok(LiveEvalBundle::default());
        }

        let mut by_dir: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
        for file in &self.layout.live_files {
            let dir = file.parent().unwrap_or(&self.layout.ael_dir).to_path_buf();
            by_dir.entry(dir).or_default().push(file.clone());
        }

        let collector_path = self.materialize_live_collector()?;
        let mut combined = LiveEvalBundle::default();

        for (dir, mut files) in by_dir {
            if failed_live_dirs.contains(&dir) {
                continue;
            }
            files.sort();

            let dir_loc = SourceLoc {
                file: if files.len() == 1 {
                    files[0].clone()
                } else {
                    dir.clone()
                },
                line: 1,
            };

            let raw_json = match self.exec_selector(
                &files,
                &collector_path,
                LIVE_BUNDLE_SELECTOR,
                &dir_loc,
                entity_by_loc,
            )? {
                KclExecOutput::Json(json) => json,
                KclExecOutput::Diagnostics(diags) => {
                    diagnostics.extend(diags);
                    failed_live_dirs.insert(dir);
                    continue;
                }
            };
            let mut obj = parse_kcl_bundle_json(&raw_json, LIVE_BUNDLE_SELECTOR)?;
            if let Some(Value::Array(arr)) = obj.remove(ENTITIES.output) {
                combined.entities.extend(arr);
            }
            if let Some(Value::Array(arr)) = obj.remove(IMPL_BINDS.output) {
                combined
                    .impl_binds
                    .extend(arr.into_iter().map(|v| (v, dir_loc.clone())));
            }
            if let Some(Value::Array(arr)) = obj.remove(SECURITY_BINDS.output) {
                combined
                    .security_binds
                    .extend(arr.into_iter().map(|v| (v, dir_loc.clone())));
            }
        }

        Ok(combined)
    }

    fn evaluate_changes(
        &self,
        failed_change_files: &BTreeSet<PathBuf>,
        entity_by_loc: &BTreeMap<SourceLoc, EntityKey>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<Vec<Change>> {
        if self.layout.change_files.is_empty() {
            return Ok(Vec::new());
        }
        let collector_path = self.materialize_changes_collector()?;

        let mut out = Vec::new();
        let mut seen_ids = BTreeSet::new();
        for file in &self.layout.change_files {
            if failed_change_files.contains(file) {
                continue;
            }
            let file_loc = SourceLoc {
                file: file.clone(),
                line: 1,
            };
            let raw_json = match self
                .exec_selector(
                    std::slice::from_ref(file),
                    &collector_path,
                    CHANGES_SELECTOR,
                    &file_loc,
                    entity_by_loc,
                )
                .with_context(|| format!("evaluating {}", file.display()))?
            {
                KclExecOutput::Json(json) => json,
                KclExecOutput::Diagnostics(diags) => {
                    diagnostics.extend(diags);
                    continue;
                }
            };
            let values = parse_kcl_instances_json(&raw_json, CHANGES_SELECTOR)?;

            for val in values {
                let mut chg: Change = serde_json::from_value(val)
                    .with_context(|| format!("deserializing Change from {}", file.display()))?;
                chg.source_file = Some(file.clone());
                if !seen_ids.insert(chg.id.clone()) {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::SpecDuplicateId,
                            format!("duplicate active Change id `{}`", chg.id),
                        )
                        .with_loc(Some(file_loc.clone())),
                    );
                }
                for waiver in &chg.waivers {
                    if let Some(diag) = waiver.rule.validate(&chg.id, Some(file_loc.clone())) {
                        diagnostics.push(diag);
                    }
                }
                out.push(chg);
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }
}

impl LiveEvalBundle {
    fn decode(self, discovered: Vec<DiscoveredEntity>) -> Result<CompiledDeclarations> {
        let mut loc_map: BTreeMap<EntityKey, SourceLoc> = discovered
            .into_iter()
            .map(|item| (item.key, item.loc))
            .collect();

        let mut entities = Vec::with_capacity(self.entities.len());
        for val in self.entities {
            let Value::Object(raw) = val else {
                continue;
            };
            let mut entity = Entity::from_raw_map(raw)
                .map_err(|err| anyhow!("decoding entity from KCL output: {err}"))?;
            entity.loc = loc_map.remove(&entity.key);
            entities.push(entity);
        }

        let mut impl_binds = Vec::with_capacity(self.impl_binds.len());
        for (val, loc) in self.impl_binds {
            let mut bind: ImplBinding = serde_json::from_value(val)
                .map_err(|err| anyhow!("decoding impl.Bind from KCL output: {err}"))?;
            bind.loc = Some(loc);
            impl_binds.push(bind);
        }

        let mut security_binds = Vec::with_capacity(self.security_binds.len());
        for (val, loc) in self.security_binds {
            let mut bind: SecurityBinding = serde_json::from_value(val)
                .map_err(|err| anyhow!("decoding security.Label from KCL output: {err}"))?;
            bind.loc = Some(loc);
            security_binds.push(bind);
        }

        Ok(CompiledDeclarations {
            entities,
            impl_binds,
            security_binds,
        })
    }
}

fn kcl_diagnostics_to_ael(
    kcl_diags: &[KclDiagnostic],
    fallback_msg: &str,
    gen_dir: &Path,
    fallback_loc: &SourceLoc,
    entity_by_loc: &BTreeMap<SourceLoc, EntityKey>,
) -> Vec<Diagnostic> {
    let canonical_gen_dir = gen_dir
        .canonicalize()
        .unwrap_or_else(|_| gen_dir.to_path_buf());
    let mut out = Vec::new();
    let mut seen: BTreeSet<(Option<SourceLoc>, String)> = BTreeSet::new();

    for kcl_diag in kcl_diags {
        if matches!(kcl_diag.level, KclLevel::Warning | KclLevel::Note) {
            continue;
        }
        let loc = extract_kcl_diag_loc(kcl_diag, &canonical_gen_dir, fallback_loc);
        let message = extract_kcl_diag_message(kcl_diag, fallback_msg);
        if !seen.insert((Some(loc.clone()), message.clone())) {
            continue;
        }
        let mut diag = Diagnostic::new(Rule::SpecSchema, message).with_loc(Some(loc.clone()));
        if let Some(entity_key) = entity_by_loc.get(&loc) {
            diag = diag.with_entity(entity_key.clone());
        }
        out.push(diag);
    }

    if out.is_empty() {
        let message = clean_fallback_kcl_message(fallback_msg);
        let mut diag =
            Diagnostic::new(Rule::SpecSchema, message).with_loc(Some(fallback_loc.clone()));
        if let Some(entity_key) = entity_by_loc.get(fallback_loc) {
            diag = diag.with_entity(entity_key.clone());
        }
        out.push(diag);
    }

    out
}

fn extract_kcl_diag_loc(
    kcl_diag: &KclDiagnostic,
    canonical_gen_dir: &Path,
    fallback_loc: &SourceLoc,
) -> SourceLoc {
    for msg in &kcl_diag.messages {
        let pos = &msg.range.0;
        if pos.filename.is_empty() {
            continue;
        }
        let raw_path = PathBuf::from(&pos.filename);
        let canonical_path = raw_path.canonicalize().unwrap_or(raw_path);
        if !canonical_path.starts_with(canonical_gen_dir) {
            return SourceLoc {
                file: canonical_path,
                line: pos.line.max(1),
            };
        }
    }
    fallback_loc.clone()
}

fn extract_kcl_diag_message(kcl_diag: &KclDiagnostic, fallback_msg: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for msg in &kcl_diag.messages {
        let trimmed = msg.message.trim();
        if trimmed.is_empty() || parts.contains(&trimmed) {
            continue;
        }
        parts.push(trimmed);
    }
    if parts.len() > 1 {
        parts.retain(|p| *p != "Instance check failed");
    }
    if parts.is_empty() {
        clean_fallback_kcl_message(fallback_msg)
    } else {
        parts.join(": ")
    }
}

fn clean_fallback_kcl_message(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "KCL schema validation failed".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn dedup_schema_diagnostics(diagnostics: &mut Vec<Diagnostic>) {
    let mut seen: BTreeSet<(Option<SourceLoc>, String)> = BTreeSet::new();
    diagnostics.retain(|diag| {
        if diag.rule != Rule::SpecSchema {
            return true;
        }
        seen.insert((diag.loc.clone(), diag.message.clone()))
    });
}

fn suppress_cascading_unresolved_refs(
    diagnostics: &mut Vec<Diagnostic>,
    failed_dir_keys: &BTreeSet<EntityKey>,
) {
    diagnostics.retain(|diag| {
        if diag.rule != Rule::SpecUnresolvedRef {
            return true;
        }
        !is_cascading_unresolved_ref(&diag.message, failed_dir_keys)
    });
}

fn is_cascading_unresolved_ref(message: &str, failed_dir_keys: &BTreeSet<EntityKey>) -> bool {
    const MARKER: &str = "unresolved target ";
    let Some(pos) = message.find(MARKER) else {
        return false;
    };
    let rest = &message[pos + MARKER.len()..];
    let target = rest.split_whitespace().next().unwrap_or("");
    failed_dir_keys.iter().any(|key| key.to_string() == target)
}

fn parse_kcl_bundle_json(raw: &str, selector: &str) -> Result<serde_json::Map<String, Value>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(serde_json::Map::new());
    }
    let mut val: Value =
        serde_json::from_str(trimmed).context("parsing KCL live bundle JSON output")?;
    if let Value::Object(ref mut obj) = val {
        if let Some(Value::Object(inner)) = obj.remove(selector) {
            return Ok(inner);
        }
        return Ok(std::mem::take(obj));
    }
    bail!("expected JSON object from KCL `{selector}` collector")
}

fn parse_kcl_instances_json(raw: &str, selector: &str) -> Result<Vec<Value>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    if trimmed.starts_with('[') {
        let arr: Vec<Value> =
            serde_json::from_str(trimmed).context("parsing KCL JSON array output")?;
        return Ok(arr);
    }

    let stream: Result<Vec<Value>, _> = serde_json::Deserializer::from_str(trimmed)
        .into_iter::<Value>()
        .collect();
    if let Ok(mut values) = stream {
        if values.len() == 1
            && let Value::Object(ref mut obj) = values[0]
            && let Some(Value::Array(arr)) = obj.remove(selector)
        {
            return Ok(arr);
        }
        return Ok(values);
    }

    let wrapped = format!("[{trimmed}]");
    let arr: Vec<Value> =
        serde_json::from_str(&wrapped).context("parsing KCL JSON object sequence output")?;
    Ok(arr)
}

fn strip_repo_root_prefix(path: &mut PathBuf, repo_root: &Path) {
    if let Ok(rel) = path.strip_prefix(repo_root) {
        *path = rel.to_path_buf();
    }
}

/// Normalize every `SourceLoc.file` and `Change.source_file` in `ws` to a repo-relative path
/// (stripping the canonical repository root parent of `ael_dir`) so CLI, MCP, and JSON outputs
/// never leak host-absolute or temporary export paths.
fn relativize_workspace_locs(ws: &mut Workspace, ael_dir: &Path) {
    let Some(repo_root) = ael_dir.parent() else {
        return;
    };
    for entity in ws.graph.entities.values_mut() {
        if let Some(loc) = entity.loc.as_mut() {
            strip_repo_root_prefix(&mut loc.file, repo_root);
        }
    }
    for diag in &mut ws.graph.diagnostics {
        if let Some(loc) = diag.loc.as_mut() {
            strip_repo_root_prefix(&mut loc.file, repo_root);
        }
    }
    for chg in &mut ws.active_changes {
        if let Some(file) = chg.source_file.as_mut() {
            strip_repo_root_prefix(file, repo_root);
        }
    }
}

/// True when `err` was caused by a permission-denied or read-only-filesystem write.
pub(crate) fn is_readonly_io(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io_err| {
                matches!(
                    io_err.kind(),
                    std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
                )
            })
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn live_collector_is_deterministic_with_and_without_security() {
        for packs in [&[][..], &[PackId::Security][..]] {
            let repo = TempDir::new().unwrap();
            let report =
                init_workspace_with_ignores(repo.path(), Some("demo"), packs, &[]).unwrap();
            let mut spec = String::from("import ael\nimport ael.ref\nimport ael.impl\n");
            if !packs.is_empty() {
                spec.push_str("import packs.security as security\n");
            }
            spec.push_str(
                r#"
ael.Component("core") { title = "Core", statement = "Runs jobs." }
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
"#,
            );
            if !packs.is_empty() {
                spec.push_str(
                    r#"security.Label(ref.component("core")) { privilege = "privileged" }"#,
                );
            }
            fs::write(report.ael_dir.join("system.k"), spec).unwrap();
            let compile = || {
                let layout = WorkspaceLayout::discover(&report.ael_dir).unwrap();
                let ws = layout.compile(None).unwrap();
                assert!(!ws.graph.has_errors(), "{:?}", ws.graph.diagnostics);
                assert_eq!(ws.graph.entities.len(), 1);
                assert_eq!(ws.graph.impl_bindings.len(), 1);
                assert_eq!(ws.graph.security_bindings.len(), packs.len());
                fs::read_to_string(report.ael_dir.join(".gen/_collect.k")).unwrap()
            };
            assert_eq!(compile(), compile());
        }
    }

    static CWD_LOCK: Mutex<()> = Mutex::new(());

    struct CwdGuard {
        original: PathBuf,
    }

    impl CwdGuard {
        fn enter(dir: &Path) -> Self {
            let original = std::env::current_dir().expect("read current_dir");
            std::env::set_current_dir(dir).expect("set current_dir");
            Self { original }
        }
    }

    impl Drop for CwdGuard {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.original);
        }
    }

    /// Manifest-based package-name inference: Cargo `[package]`, scoped/plain `package.json`,
    /// `go.mod` module paths, `pyproject.toml` `[project]`, and a relative `.` that falls back to
    /// the canonical directory name (a virtual workspace skips to the next manifest).
    #[test]
    fn infer_package_name_reads_manifests_and_falls_back_to_directory_names() {
        let _lock = CWD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for (manifest, contents, expected) in [
            (
                "Cargo.toml",
                "[package]\nname = \"ledger-core\"\nversion = \"0.1.0\"\n",
                "ledger-core",
            ),
            (
                "package.json",
                r#"{"name": "@acme/web-console", "version": "1.0.0"}"#,
                "web-console",
            ),
            ("package.json", r#"{"name": "plain-ui"}"#, "plain-ui"),
            (
                "go.mod",
                "// comment line\nmodule github.com/acme/order-router // inline\n\ngo 1.24\n",
                "order-router",
            ),
            (
                "pyproject.toml",
                "[build-system]\nrequires = []\n\n[project]\nname = \"feature-store\"\n",
                "feature-store",
            ),
            (
                "mix.exs",
                "defmodule FeatureStore.MixProject do\n  def project, do: [app: :feature_store]\nend\n",
                "feature_store",
            ),
            (
                "mix.exs",
                "# app: :old\ndefmodule Real.MixProject do\n  @app :real_app\n  @moduledoc \"app: :fake\"\n  def project, do: [app: @app]\nend\n",
                "real_app",
            ),
        ] {
            let tmp = TempDir::new().unwrap();
            fs::write(tmp.path().join(manifest), contents).unwrap();
            assert_eq!(infer_package_name(tmp.path()), expected, "{manifest}");
        }

        // A relative `.` resolves through `current_dir()`; a suffixed path ending in `sub/..` has
        // no `file_name()` and must still infer the canonical directory, never `"app"`.
        let cargo_tmp = TempDir::new().unwrap();
        fs::write(
            cargo_tmp.path().join("Cargo.toml"),
            "[package]\nname = \"ledger-core\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::create_dir(cargo_tmp.path().join("sub")).unwrap();
        let dotdot = cargo_tmp.path().join("sub/..");
        {
            let _guard = CwdGuard::enter(cargo_tmp.path());
            assert_eq!(infer_package_name(Path::new(".")), "ledger-core");
            let report = init_workspace_with_ignores(Path::new("."), None, &[], &[]).unwrap();
            assert_eq!(report.package_name, "ledger_core");
        }

        let bare_parent = TempDir::new().unwrap();
        let named_dir = bare_parent.path().join("payments-service");
        fs::create_dir_all(&named_dir).unwrap();
        {
            let _guard = CwdGuard::enter(&named_dir);
            assert_eq!(infer_package_name(Path::new(".")), "payments-service");
            let report = init_workspace_with_ignores(Path::new("."), None, &[], &[]).unwrap();
            assert_eq!(report.package_name, "payments_service");
        }

        // A virtual Cargo workspace (no `[package]`) falls through to the next manifest.
        let ws_dir = TempDir::new().unwrap();
        fs::write(
            ws_dir.path().join("Cargo.toml"),
            "[workspace]\nmembers = [\"crates/*\"]\n",
        )
        .unwrap();
        fs::write(
            ws_dir.path().join("pyproject.toml"),
            "[project]\nname = \"fallback-py\"\n",
        )
        .unwrap();
        assert_eq!(infer_package_name(ws_dir.path()), "fallback-py");
        assert_eq!(infer_package_name(&dotdot), "ledger-core");
    }
}
