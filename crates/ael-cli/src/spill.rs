use crate::daemon::client::{ensure_runtime_dir, runtime_dir_for};
use std::{
    fs,
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
pub(crate) const DEFAULT_MAX_LINES: usize = 120;
const MAX_SPILL_FILES: usize = 20;

#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct SpillRecord {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    pub summary: String,
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub detail: serde_json::Value,
}

#[derive(Debug, Clone)]
pub(crate) struct SpillResult {
    pub path: std::path::PathBuf,
    pub record_count: usize,
    pub bytes: usize,
}

pub(crate) fn should_spill(rendered: &str, max_lines: usize, no_spill: bool) -> bool {
    !no_spill && max_lines != 0 && rendered.lines().nth(max_lines).is_some()
}
pub(crate) fn write_jsonl_spill(
    canonical_root: &std::path::Path,
    command: &str,
    records: &[SpillRecord],
) -> anyhow::Result<SpillResult> {
    let dir = runtime_dir_for(canonical_root).join("out");
    ensure_runtime_dir(&dir)?;
    let ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let path = dir.join(format!("{command}-{ms}-{}.jsonl", std::process::id()));
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    for record in records {
        serde_json::to_writer(&mut tmp, record)?;
        tmp.write_all(b"\n")?;
    }
    let bytes = tmp.as_file().metadata()?.len() as usize;
    tmp.persist(&path)?;
    prune(&dir);
    Ok(SpillResult {
        path,
        record_count: records.len(),
        bytes,
    })
}

fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "jsonl" {
                return None;
            }
            Some((entry.metadata().ok()?.modified().ok()?, path))
        })
        .collect::<Vec<_>>();
    files.sort_unstable();
    for (_, file) in files.into_iter().rev().skip(MAX_SPILL_FILES) {
        let _ = fs::remove_file(file);
    }
}

#[derive(clap::Args)]
pub(crate) struct Overflow {
    /// Maximum inline lines (0 for unlimited).
    #[arg(long,default_value_t=DEFAULT_MAX_LINES,value_name="N")]
    max_lines: usize,
    /// Print the entire report inline.
    #[arg(long)]
    no_spill: bool,
}

impl SpillRecord {
    pub(crate) fn new(kind: &'static str, summary: String, detail: serde_json::Value) -> Self {
        Self {
            kind,
            summary,
            detail,
            tier: None,
            entity: None,
            component: None,
            file: None,
            field: None,
        }
    }
}
impl Overflow {
    pub(crate) fn write(
        &self,
        out: &mut impl Write,
        root: &Path,
        command: &'static str,
        rendered: String,
        records: impl FnOnce() -> anyhow::Result<Vec<SpillRecord>>,
    ) -> anyhow::Result<()> {
        if !should_spill(&rendered, self.max_lines, self.no_spill) {
            write!(out, "{rendered}")?;
            return Ok(());
        }
        let records = records()?;
        let result = write_jsonl_spill(&root.canonicalize()?, command, &records)?;
        let mut counts = std::collections::BTreeMap::new();
        for record in &records {
            *counts.entry(record.kind).or_insert(0usize) += 1;
        }
        for line in rendered
            .lines()
            .take(3)
            .take_while(|line| command != "check" || !line.starts_with("  ["))
        {
            writeln!(out, "{line}")?;
        }
        writeln!(
            out,
            "{} records ({} bytes): {} (JSONL fields: kind, tier, entity, component, file, field, summary, detail)",
            result.record_count,
            result.bytes,
            result.path.display()
        )?;
        let limit = if command == "check" { counts.len() } else { 16 };
        for (kind, count) in counts.iter().take(limit) {
            writeln!(out, "  {kind}: {count}")?;
        }
        let unowned = ael_model::Rule::BindUnownedFile.as_str();
        let sample_unowned = !records
            .iter()
            .any(|r| r.kind != unowned && r.tier != Some("heuristic"));
        for record in records
            .iter()
            .filter(|r| r.kind != "report" && r.tier != Some("heuristic"))
            .filter(|r| r.kind != unowned || sample_unowned)
            .take(12)
        {
            writeln!(
                out,
                "  {}",
                record.summary.lines().next().unwrap_or_default()
            )?;
        }
        match command {
            "check" if counts.keys().any(|kind| kind.starts_with("depth/")) => {
                writeln!(out, "ael audit")?;
                return Ok(());
            }
            "check" => {}
            "reconcile" => writeln!(out, "ael reconcile --section divergences")?,
            "map" => writeln!(out, "ael map --no-spill")?,
            _ => writeln!(out, "ael contract --no-spill -")?,
        }
        writeln!(
            out,
            "head -n 10 '{}'",
            result.path.display().to_string().replace('\'', "'\"'\"'")
        )?;
        Ok(())
    }
}
