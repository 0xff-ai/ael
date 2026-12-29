//! `ael export`: a workspace frozen into one JSON Lines file, and the Workbench that reads it.
//!
//! The first line is a [`Header`]. Every other line is a [`Record`]: a snapshot chunk under the
//! name the Workbench asks for it by (`SnapshotChunks` in `ui/src/ael/chunks.ts`).
//!
//! An entity's context repeats its whole neighborhood, so entities share most of their content.
//! Their chunks refer to one [`Pool`] per workspace instead, which `ui/src/ael/jsonl.ts` resolves.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ael_engine::schema::WorkspacesReport;
use ael_engine::{
    CheckOptions, ContextScope, DEFAULT_HISTORY_COMMIT_LIMIT, Engine, EngineConfig, EngineError,
    EngineResult, ShowQuery, ShowReport,
};
use ael_model::{GitRevisions, Rule};
use anyhow::{Context, Result};
use fs_err as fs;
use serde::Serialize;
use serde_json::{Value, json};

use crate::daemon::NamedWorkspace;
use crate::daemon::protocol::{CliContextRequest, CliRpc as _};
use crate::daemon::router::{embedded_assets, relativized, resolve_named_workspaces};

/// The data file's name inside an exported site.
const DATA_FILE: &str = "workbench.jsonl";
/// Opens the tag that marks an exported page. [`ensure_replaceable`] looks for it.
const SNAPSHOT_META: &str = "<meta name=\"ael-snapshot\"";
const FORMAT: &str = "ael-workbench";
/// Raise when a reader of the previous version would misread the file.
const FORMAT_VERSION: u32 = 1;

#[derive(Serialize)]
struct Header {
    format: &'static str,
    version: u32,
    ael_version: &'static str,
    /// Lines that follow, so that a reader can tell a truncated file.
    records: usize,
}

/// `path` stays the first field: the Workbench indexes lines by it without parsing `data`.
#[derive(Serialize)]
struct Record<'a, T> {
    path: &'a str,
    data: T,
}

/// Every record of an export, already serialized.
#[derive(Default)]
struct Records(Vec<String>);

impl Records {
    fn push(&mut self, path: &str, data: impl Serialize) -> Result<()> {
        self.0.push(serde_json::to_string(&Record { path, data })?);
        Ok(())
    }

    fn write_to(&self, path: &Path) -> Result<()> {
        let mut out = BufWriter::new(fs::File::create(path)?);
        let header = Header {
            format: FORMAT,
            version: FORMAT_VERSION,
            ael_version: env!("CARGO_PKG_VERSION"),
            records: self.0.len(),
        };
        writeln!(out, "{}", serde_json::to_string(&header)?)?;
        for line in &self.0 {
            writeln!(out, "{line}")?;
        }
        out.into_inner().map_err(io::IntoInnerError::into_error)?;
        Ok(())
    }
}

/// Distinct values of a workspace's entity chunks, referred to by position.
#[derive(Default)]
struct Pool {
    values: Vec<Value>,
    positions: HashMap<String, usize>,
}

impl Pool {
    fn add(&mut self, value: Value) -> usize {
        *self.positions.entry(value.to_string()).or_insert_with(|| {
            self.values.push(value);
            self.values.len() - 1
        })
    }

    /// `value` with each list inside its objects as `{"$list": [position…]}` and each multi-line
    /// text as `{"$lines": [position…]}`. Pooled values themselves stay whole.
    fn encode(&mut self, value: Value) -> Value {
        match value {
            Value::Object(fields) => fields
                .into_iter()
                .map(|(name, field)| (name, self.encode(field)))
                .collect(),
            Value::Array(items) => {
                let positions: Vec<usize> = items.into_iter().map(|item| self.add(item)).collect();
                json!({ "$list": positions })
            }
            Value::String(text) if text.contains('\n') => {
                let positions: Vec<usize> =
                    text.split('\n').map(|line| self.add(line.into())).collect();
                json!({ "$lines": positions })
            }
            scalar => scalar,
        }
    }
}

/// Write `root` and the named workspaces to the target: a directory any static host can serve, or
/// with `--data-only` the data file alone.
pub(crate) fn run(root: &Path, args: &ExportArgs, out: &mut impl Write) -> Result<()> {
    let ExportArgs {
        target,
        data_only,
        source,
        workspaces,
        ui_dir,
    } = args;
    let data_only = *data_only;
    if data_only && target.is_dir() {
        return Err(crate::UsageError(format!(
            "{} is a directory. Name a file for --data-only",
            target.display()
        ))
        .into());
    }
    if !data_only && target.extension().is_some_and(|ext| ext == "jsonl") {
        return Err(crate::UsageError(format!(
            "{} names a data file. Pass --data-only to write one",
            target.display()
        ))
        .into());
    }
    // Everything that can refuse the target runs before the export itself.
    let assets = if data_only {
        Vec::new()
    } else {
        ensure_replaceable(target)?;
        site_assets(ui_dir.as_deref())?
    };

    let mut roots = vec![("self".to_owned(), root.canonicalize()?)];
    roots.extend(resolve_named_workspaces(workspaces)?);
    let mut records = Records::default();
    records.push(
        "workspaces",
        WorkspacesReport {
            workspaces: roots.iter().map(|(name, _)| name.clone()).collect(),
        },
    )?;
    let mut summary = Vec::new();
    for (name, root) in &roots {
        let counts = export_workspace(&mut records, name, root, *source)
            .with_context(|| format!("exporting workspace `{name}`"))?;
        summary.push(format!(
            "  {name}: {}, {}, {} with their text",
            crate::render::plural(counts.entities, "entity", "entities"),
            crate::render::plural(counts.files, "file", "files"),
            counts.texts
        ));
    }

    if data_only {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        records.write_to(target)?;
    } else {
        // Asset names carry content hashes: an earlier export's would pile up.
        let old_assets = target.join("assets");
        if old_assets.exists() {
            fs::remove_dir_all(old_assets)?;
        }
        for (name, bytes) in &assets {
            let path = target.join(name);
            fs::create_dir_all(path.parent().unwrap_or(target))?;
            fs::write(path, bytes)?;
        }
        records.write_to(&target.join(DATA_FILE))?;
    }

    writeln!(out, "Exported {}", target.display())?;
    for line in summary {
        writeln!(out, "{line}")?;
    }
    if !data_only {
        writeln!(
            out,
            "Publish the directory on any static host. To view it here, serve it over HTTP, for example:\n  python3 -m http.server --directory {}",
            target.display()
        )?;
        note_unignored_site(&roots[0].1, target, out)?;
    }
    Ok(())
}

/// Warn when the site lies in the workspace and `ael check` would read its scripts as source that
/// no component owns. `root` is canonical.
fn note_unignored_site(root: &Path, target: &Path, out: &mut impl Write) -> Result<()> {
    let target = target.canonicalize()?;
    let Ok(site) = target.strip_prefix(root) else {
        return Ok(());
    };
    let report = Engine::new(EngineConfig::new(root.to_owned()))?.check(&CheckOptions::default())?;
    let unowned = report.diagnostics().iter().any(|diag| {
        diag.rule == Rule::BindUnboundFile
            && diag
                .loc
                .as_ref()
                .is_some_and(|loc| loc.file.starts_with(site))
    });
    if unowned {
        writeln!(
            out,
            "`ael check` now reports the exported scripts as unowned source. Add {} to .gitignore or to `ignore` in .ael/kcl.mod, or export outside the workspace.",
            site.display()
        )?;
    }
    Ok(())
}

/// Refuse to mix an export into a directory that holds anything else.
///
/// An export deletes `assets/`, so a data file alone is not proof: `--data-only` can write one into
/// a site that has assets of its own. Only an exported page carries [`SNAPSHOT_META`].
fn ensure_replaceable(dir: &Path) -> Result<()> {
    let mut entries = match fs::read_dir(dir) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err)
            if err.kind() == io::ErrorKind::NotADirectory
                || fs::metadata(dir).is_ok_and(|meta| !meta.is_dir()) =>
        {
            return Err(crate::UsageError(format!(
                "{} is a file. Name a directory for the site",
                dir.display()
            ))
            .into());
        }
        entries => entries?,
    };
    let exported =
        fs::read_to_string(dir.join("index.html")).is_ok_and(|html| html.contains(SNAPSHOT_META));
    if entries.next().is_some() && !(exported && dir.join(DATA_FILE).is_file()) {
        return Err(crate::UsageError(format!(
            "{} is not empty and holds no earlier export",
            dir.display()
        ))
        .into());
    }
    Ok(())
}

/// The Workbench's files, with an `index.html` that reads [`DATA_FILE`] and names its assets
/// relative to itself, so that the site works under any path.
fn site_assets(ui_dir: Option<&Path>) -> Result<Vec<(String, Vec<u8>)>> {
    let mut assets = match ui_dir {
        Some(dir) => {
            let dir = crate::validate_existing_dir("--ui-dir", dir)?;
            let mut files = Vec::new();
            collect_files(&dir, &dir, &mut files)?;
            files
                .into_iter()
                .map(|name| Ok((name.clone(), fs::read(dir.join(name))?)))
                .collect::<Result<Vec<_>>>()?
        }
        None => embedded_assets()
            .iter()
            .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
            .collect(),
    };
    let index = assets
        .iter_mut()
        .find(|(name, _)| name == "index.html")
        .ok_or_else(|| {
            crate::UsageError(match ui_dir {
                Some(dir) => format!("--ui-dir {} has no index.html", dir.display()),
                None => {
                    "this ael has no embedded Workbench. Pass --ui-dir or --data-only".to_owned()
                }
            })
        })?;
    let html = std::str::from_utf8(&index.1).context("index.html is not UTF-8")?;
    let (before, after) = html
        .split_once("<head>")
        .context("the Workbench's index.html has no <head>")?;
    index.1 = format!(
        "{before}<head>\n    {SNAPSHOT_META} content=\"{DATA_FILE}\" />{}",
        after.replace("=\"/assets/", "=\"./assets/")
    )
    .into_bytes();
    Ok(assets)
}

/// Every file below `dir`, relative to `base` with `/` separators, in name order.
fn collect_files(base: &Path, dir: &Path, files: &mut Vec<String>) -> Result<()> {
    let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect_files(base, &path, files)?;
        } else if kind.is_file() {
            let name = path
                .strip_prefix(base)?
                .to_str()
                .with_context(|| format!("{} is not UTF-8", path.display()))?;
            files.push(name.replace(std::path::MAIN_SEPARATOR, "/"));
        }
    }
    Ok(())
}

struct Counts {
    entities: usize,
    files: usize,
    texts: usize,
}

fn export_workspace(
    records: &mut Records,
    name: &str,
    root: &Path,
    source: bool,
) -> Result<Counts> {
    let open = || Engine::new(EngineConfig::new(root.to_owned()));
    let mut engine = open()?;
    let graph = engine.show(&ShowQuery::All)?;
    if !graph.compile_errors().is_empty() {
        return Err(
            EngineError::Compile(anyhow::anyhow!(graph.compile_errors().join("\n"))).into(),
        );
    }
    let ShowReport::Query { matches, .. } = &graph else {
        unreachable!("ShowQuery::All answers with a query report")
    };

    let mut save = |chunk: &str, value: Value| records.push(&format!("w/{name}/{chunk}"), value);
    save("graph", relativized(&graph, root)?)?;
    save("map", relativized(&engine.map()?, root)?)?;
    save(
        "check",
        relativized(&engine.check(&CheckOptions::default())?, root)?,
    )?;
    save("scan", relativized(&engine.scan()?, root)?)?;
    // A snapshot has no revision pickers. Publishing local branch names would serve no reader.
    save("revisions", json!(GitRevisions::default()))?;
    save("git", json!(engine.git_state()))?;

    let entities = map_with_engines(matches, &open, |engine, detail| {
        entity_chunk(engine, &detail.entity.key.to_string(), root, source)
    })?;

    let mut files = BTreeSet::new();
    let spec_dir = root.join(".ael");
    let mut spec_files = Vec::new();
    collect_files(root, &spec_dir, &mut spec_files)?;
    files.extend(spec_files.into_iter().filter(|file| file.ends_with(".k")));
    for binding in matches.iter().filter_map(|m| m.impl_binding.as_ref()) {
        files.extend(
            binding
                .code
                .iter()
                .filter_map(|code| code.file_path())
                .chain(binding.verifiers.iter().filter_map(|v| v.file_path()))
                .map(str::to_owned),
        );
    }
    let mut anchors = BTreeMap::new();
    let mut pool = Pool::default();
    for (index, entity) in entities.into_iter().enumerate() {
        for anchor in entity.anchors {
            if let Some(file) = anchor["file"].as_str() {
                files.insert(file.to_owned());
            }
            anchors.insert(anchor.to_string(), anchor);
        }
        save(&format!("entity/{index}"), pool.encode(entity.chunk))?;
    }
    save("pool", Value::Array(pool.values))?;
    save("anchors", json!(anchors.into_values().collect::<Vec<_>>()))?;

    // A binding can name a missing, hidden or outside file. The engine refuses those, as it does
    // for `ael serve`.
    let files: Vec<String> = files
        .into_iter()
        .filter(|file| engine.confine_workspace_file(file).is_ok())
        .collect();
    let contracts = map_with_engines(&files, &open, |engine, file| {
        let contract = engine.edit_contracts(std::slice::from_ref(file))?;
        Ok(json!({ "contract": relativized(&contract, root)? }))
    })?;
    let mut file_index = BTreeMap::new();
    let mut texts = 0;
    for (index, (file, contract)) in files.into_iter().zip(contracts).enumerate() {
        save(&format!("file/{index}"), contract)?;
        let lines = if source || file.starts_with(".ael/") {
            read_source(&engine, &file)?
        } else {
            None
        };
        let has_source = lines.is_some();
        if let Some(lines) = lines {
            texts += 1;
            save(&format!("source/{index}"), json!(lines))?;
        }
        file_index.insert(file, json!({ "index": index, "hasSource": has_source }));
    }
    let entity_index: BTreeMap<String, usize> = matches
        .iter()
        .enumerate()
        .map(|(index, detail)| (detail.entity.key.to_string(), index))
        .collect();
    let counts = Counts {
        entities: matches.len(),
        files: file_index.len(),
        texts,
    };
    save(
        "index",
        json!({ "entities": entity_index, "files": file_index }),
    )?;
    Ok(counts)
}

/// Engines an export reads with at once.
const MAX_ENGINES: usize = 8;

/// `run` over `items`, in order, on a few threads with an engine each.
///
/// Each engine keeps its own cache. A shared one is locked for the length of a read, which would
/// leave the threads waiting for each other.
fn map_with_engines<T: Sync, R: Send>(
    items: &[T],
    open: &(impl Fn() -> EngineResult<Engine> + Sync),
    run: impl Fn(&mut Engine, &T) -> Result<R> + Sync,
) -> Result<Vec<R>> {
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(MAX_ENGINES);
    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, R)>> {
        let mut engine = open()?;
        let mut done = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(index) else {
                return Ok(done);
            };
            done.push((index, run(&mut engine, item)?));
        }
    };
    let mut results = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("an export thread panicked"))
            .collect::<Result<Vec<_>>>()
    })?
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    results.sort_by_key(|(index, _)| *index);
    Ok(results.into_iter().map(|(_, result)| result).collect())
}

struct EntityChunk {
    chunk: Value,
    anchors: Vec<Value>,
}

fn entity_chunk(
    engine: &mut Engine,
    key: &str,
    root: &Path,
    snippets: bool,
) -> Result<EntityChunk> {
    let mut context = |scope, snippets| {
        CliContextRequest {
            compact: false,
            targets: vec![key.to_owned()],
            snippets,
            scope,
        }
        .evaluate(engine)
    };
    let full = relativized(&context(ContextScope::Full, snippets)?, root)?;
    let essential: Vec<String> = context(ContextScope::Essential, false)?
        .envelope
        .entities
        .iter()
        .map(|entity| entity.key.to_string())
        .collect();
    let history = relativized(&engine.history(key, DEFAULT_HISTORY_COMMIT_LIMIT)?, root)?;
    let anchors = full["envelope"]["resolved_anchors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Ok(EntityChunk {
        chunk: json!({ "context": full, "essential": essential, "history": history }),
        anchors,
    })
}

/// Every line of `file`, or `None` when it is larger than the Workbench shows.
fn read_source(engine: &Engine, file: &str) -> Result<Option<Vec<String>>> {
    let mut lines = Vec::new();
    loop {
        let slice = match engine.read_source_slice(file, lines.len() + 1, usize::MAX) {
            Ok(slice) => slice,
            Err(EngineError::InvalidInput(_)) if lines.is_empty() => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        lines.extend(slice.lines);
        if lines.len() >= slice.total {
            return Ok(Some(lines));
        }
    }
}

/// Where `ael export` writes, as given on the command line.
#[derive(clap::Args)]
pub(crate) struct ExportArgs {
    /// Directory to write the site to, or with `--data-only` the file.
    #[arg(value_name = "PATH")]
    pub(crate) target: PathBuf,
    /// Write only the JSON Lines data file, without the Workbench.
    #[arg(long, conflicts_with = "ui_dir")]
    pub(crate) data_only: bool,
    /// Include the text of every project file the specification binds. Without it the export holds the text of `.ael/` and the signatures of bound symbols, which for a constant include its value.
    #[arg(long)]
    pub(crate) source: bool,
    /// Also export the workspace in DIR as NAME (repeatable). `--root` is always `self`.
    #[arg(long = "workspace", value_name = "NAME=DIR")]
    pub(crate) workspaces: Vec<NamedWorkspace>,
    /// Export built UI assets from this directory instead of the embedded Workbench.
    #[arg(long)]
    pub(crate) ui_dir: Option<PathBuf>,
}
