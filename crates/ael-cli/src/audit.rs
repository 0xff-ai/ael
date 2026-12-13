use crate::{
    AuditAction, AuditArgs, CheckFlags, CliCheckRequest, DepthSlice, call_or_local,
    daemon::client::{ensure_runtime_dir, runtime_dir_for},
    finding_record,
    spill::should_spill,
    write_json,
};
use ael_engine::session::{DensityMetrics, DepthAdvisory, relations};
use ael_model::{Rule, Severity};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AuditFindingRecord {
    pub id: String,
    pub fingerprint: String,
    pub topic: String,
    pub slug: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    pub summary: String,
    pub detail: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(crate) enum AuditEvent {
    Scan {
        run: u64,
        ts_ms: u64,
        entities: usize,
        errors: usize,
        warnings: usize,
        coverage_modeled: usize,
        coverage_total: usize,
        density: DensityMetrics,
        findings: Vec<AuditFindingRecord>,
    },
    Keep {
        ts_ms: u64,
        finding_id: String,
        fingerprint: String,
        reason: String,
    },
    Reopen {
        ts_ms: u64,
        finding_id: String,
    },
}

#[derive(Default, Serialize)]
struct Scorecard {
    trajectory: Vec<Run>,
    kept: BTreeMap<String, Disposition>,
    resolved: Vec<(u64, String)>,
    open: BTreeMap<String, AuditFindingRecord>,
    #[serde(skip)]
    stale: Vec<String>,
    #[serde(skip)]
    new: BTreeSet<String>,
}
#[derive(Serialize)]
struct Disposition {
    fingerprint: String,
    reason: String,
}
#[derive(Serialize)]
struct Run {
    run: u64,
    entities: usize,
    errors: usize,
    warnings: usize,
    coverage_modeled: usize,
    coverage_total: usize,
    density: DensityMetrics,
    open: usize,
    kept: usize,
    resolved: usize,
    new: usize,
}
impl Scorecard {
    fn matches_scan(&self, event: &AuditEvent) -> bool {
        let (
            Some(last),
            AuditEvent::Scan {
                entities,
                errors,
                warnings,
                coverage_modeled,
                coverage_total,
                density,
                findings,
                ..
            },
        ) = (self.trajectory.last(), event)
        else {
            return false;
        };
        // Before projection, open includes kept findings from the latest scan.
        last.entities == *entities
            && last.errors == *errors
            && last.warnings == *warnings
            && last.coverage_modeled == *coverage_modeled
            && last.coverage_total == *coverage_total
            && last.density == *density
            && self.open.len() == findings.len()
            && findings.iter().all(|finding| {
                self.open
                    .get(&finding.id)
                    .is_some_and(|previous| previous.fingerprint == finding.fingerprint)
            })
    }

    fn apply(&mut self, event: AuditEvent) {
        match event {
            AuditEvent::Keep {
                finding_id,
                fingerprint,
                reason,
                ..
            } => {
                self.kept.insert(
                    finding_id,
                    Disposition {
                        fingerprint,
                        reason,
                    },
                );
            }
            AuditEvent::Reopen { finding_id, .. } => {
                self.kept.remove(&finding_id);
            }
            AuditEvent::Scan {
                run,
                entities,
                errors,
                warnings,
                coverage_modeled,
                coverage_total,
                density,
                findings,
                ..
            } => {
                let next: BTreeMap<_, _> =
                    findings.into_iter().map(|f| (f.id.clone(), f)).collect();
                self.new = next
                    .keys()
                    .filter(|id| !self.open.contains_key(*id))
                    .cloned()
                    .collect();
                let before = self.resolved.len();
                self.resolved.extend(
                    self.open
                        .keys()
                        .filter(|id| !next.contains_key(*id))
                        .map(|id| (run, id.clone())),
                );
                self.stale.clear();
                self.kept.retain(|id, d| {
                    let Some(f) = next.get(id) else { return false };
                    if d.fingerprint == f.fingerprint {
                        return true;
                    }
                    self.stale.push(id.clone());
                    false
                });
                self.open = next;
                self.trajectory.push(Run {
                    run,
                    entities,
                    errors,
                    warnings,
                    coverage_modeled,
                    coverage_total,
                    density,
                    open: self.open.len() - self.kept.len(),
                    kept: self.kept.len(),
                    resolved: self.resolved.len() - before,
                    new: self.new.len(),
                });
            }
        }
    }
    fn report(&self, out: &mut impl Write, json: bool, pretty: bool) -> Result<()> {
        if json {
            return write_json(out, self, pretty);
        }
        writeln!(
            out,
            "# AEL Audit Scorecard\nTRAJECTORY ({} runs)",
            self.trajectory.len()
        )?;
        for r in &self.trajectory {
            let d = &r.density;
            writeln!(
                out,
                "#{} entities={} density={}.{}e/ent {}w/stmt open={} kept={} (-{} resolved, +{} new)",
                r.run,
                r.entities,
                d.edges_per_entity_tenths / 10,
                d.edges_per_entity_tenths % 10,
                d.avg_statement_words,
                r.open,
                r.kept,
                r.resolved,
                r.new
            )?;
        }
        writeln!(
            out,
            "KEPT WITH REASON ({}) — review deliberate exceptions first",
            self.kept.len()
        )?;
        for (id, d) in &self.kept {
            writeln!(out, "  {id} (fp:{}): \"{}\"", d.fingerprint, d.reason)?;
        }
        writeln!(out, "RESOLVED BY EDIT ({})", self.resolved.len())?;
        for (run, id) in &self.resolved {
            writeln!(out, "  #{run} {id}")?;
        }
        writeln!(out, "OPEN ({})", self.open.len())?;
        for f in self.open.values() {
            writeln!(out, "  {} | {}", f.id, f.summary)?;
        }
        Ok(())
    }
}

fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
fn scan(root: &Path, daemon: bool, run: u64) -> Result<Option<AuditEvent>> {
    let report = call_or_local(
        root,
        daemon,
        &CliCheckRequest {
            strict: CheckFlags {
                depth: true,
                strict: false,
            },
            base: None,
            yes: true,
            only_new: false,
        },
    )?;
    if report.diagnostics().iter().any(|d| {
        d.severity == Severity::Error
            && matches!(d.rule, Rule::ModelSchema | Rule::ModelImportIsolation)
    }) {
        eprintln!("{}", report.render_text());
        return Ok(None);
    }
    let e = report
        .evaluated()
        .expect("draft evaluation accepts working tree");
    let mut findings = Vec::new();
    for a in e.depth.as_ref().unwrap() {
        let row = finding_record(a)?;
        let id = a.finding_id();
        let summary = match a {
            DepthAdvisory::SymbolInProse { symbols, .. }
            | DepthAdvisory::ChangeSymbolInProse { symbols, .. } => symbols.join(", "),
            _ => row.summary,
        };
        findings.push(AuditFindingRecord {
            fingerprint: e.finding_fingerprints[&id].clone(),
            id,
            topic: a.topic().into(),
            slug: row.kind.into(),
            entity: row.entity,
            component: row.component,
            file: row.file,
            field: row.field,
            summary,
            detail: row.detail,
        });
    }
    Ok(Some(AuditEvent::Scan {
        run,
        ts_ms: now()?,
        entities: e.entities,
        errors: report.error_count(),
        warnings: report.warning_count(),
        coverage_modeled: e.coverage.modeled_public_symbols,
        coverage_total: e.coverage.total_public_symbols,
        density: e.density.clone(),
        findings,
    }))
}

fn append(log: &mut fs::File, event: &AuditEvent) -> Result<()> {
    let mut bytes = serde_json::to_vec(event)?;
    bytes.push(b'\n');
    log.write_all(&bytes)?;
    Ok(())
}
fn usage(message: &str) -> Result<ExitCode> {
    eprintln!("error: {message}");
    Ok(ExitCode::from(2))
}

pub(super) fn run(
    root: &Path,
    args: AuditArgs,
    daemon: bool,
    out: &mut impl Write,
) -> Result<ExitCode> {
    let dir = runtime_dir_for(&root.canonicalize()?).join("audit");
    if let Some(AuditAction::Keep { reason, .. }) = &args.action
        && reason.chars().filter(|c| !c.is_whitespace()).count() < 12
    {
        return usage("reason needs at least 12 non-whitespace characters");
    }
    let path = dir.join("events.jsonl");
    if matches!(args.action, Some(AuditAction::Reset)) {
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    let mut card = Scorecard::default();
    let projection = matches!(args.action, Some(AuditAction::Report { .. }));
    let log = if projection {
        if path.exists() {
            Some(fs::File::open(&path)?)
        } else {
            None
        }
    } else {
        ensure_runtime_dir(&dir)?;
        Some(
            OpenOptions::new()
                .read(true)
                .append(true)
                .create(true)
                .mode(0o600)
                .open(&path)?,
        )
    };
    if let Some(file) = &log {
        if projection {
            file.lock_shared()?;
        } else {
            file.lock()?;
        }
        for line in BufReader::new(file).lines() {
            card.apply(serde_json::from_str(&line?)?);
        }
    }
    if let Some(AuditAction::Report {
        out: dest,
        json,
        pretty,
    }) = args.action
    {
        card.open.retain(|id, _| !card.kept.contains_key(id));
        if let Some(dest) = dest {
            card.report(&mut fs::File::create(dest)?, json, pretty)?;
        } else {
            card.report(out, json, pretty)?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    let mut log = log.unwrap();
    let filter = DepthSlice {
        only: args.only,
        kind: args.kind,
        file: args.file,
        component: args.component,
        all_prose: args.all_prose,
    };
    let sliced = !filter.only.is_empty()
        || filter.kind.is_some()
        || filter.component.is_some()
        || filter.file.is_some();
    let needs_scan = match args.action {
        None => !sliced || card.trajectory.is_empty(),
        Some(AuditAction::Keep { .. }) => card.trajectory.is_empty(),
        _ => false,
    };
    let mut unchanged = false;
    if needs_scan {
        let Some(event) = scan(root, daemon, card.trajectory.len() as u64 + 1)? else {
            return Ok(ExitCode::from(2));
        };
        unchanged = card.matches_scan(&event);
        if !unchanged {
            append(&mut log, &event)?;
            card.apply(event);
        }
    }
    match args.action {
        Some(AuditAction::Keep { finding_id, reason }) => {
            let Some(f) = card.open.get(&finding_id) else {
                return usage("unknown finding ID");
            };
            let fingerprint = f.fingerprint.clone();
            writeln!(out, "KEPT {finding_id} (fp:{fingerprint}): \"{reason}\"")?;
            append(
                &mut log,
                &AuditEvent::Keep {
                    ts_ms: now()?,
                    finding_id,
                    fingerprint,
                    reason,
                },
            )?;
        }
        Some(AuditAction::Reopen { finding_id }) => {
            if !card.kept.contains_key(&finding_id) {
                return usage("no active keep for finding ID");
            }
            append(
                &mut log,
                &AuditEvent::Reopen {
                    ts_ms: now()?,
                    finding_id,
                },
            )?;
        }
        None => {
            card.open.retain(|id, f| {
                !card.kept.contains_key(id)
                    && (filter.all_prose || f.detail["confidence"] != "heuristic")
                    && filter.matches(
                        &serde_json::from_value(f.detail.clone()).expect("serialized advisory"),
                    )
            });
            if args.json {
                write_json(out, &card, args.pretty)?;
            } else {
                let view = View::new(&card, &filter, args.all || sliced, unchanged);
                let inline = view.render(None)?;
                if should_spill(&inline, args.max_lines, args.no_spill)
                    || (!args.no_spill
                        && args.max_lines != 0
                        && view.delta
                        && view.remaining() > 25)
                {
                    let run = dir.join(format!("run-{}", view.run.run));
                    spill(&dir, &run, &view.topics)?;
                    write!(out, "{}", view.render(Some(&run))?)?;
                } else {
                    write!(out, "{inline}")?;
                }
            }
        }
        _ => unreachable!(),
    }
    Ok(ExitCode::SUCCESS)
}

type Topics<'a> = BTreeMap<&'a str, Vec<&'a AuditFindingRecord>>;
fn spill(dir: &Path, run: &Path, topics: &Topics) -> Result<()> {
    ensure_runtime_dir(run)?;
    for (topic, findings) in topics {
        let mut tmp = tempfile::NamedTempFile::new_in(run)?;
        for f in findings {
            serde_json::to_writer(&mut tmp, f)?;
            writeln!(tmp)?;
        }
        tmp.persist(run.join(format!("{topic}.jsonl")))?;
    }
    let mut runs = fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| {
            Some((
                e.file_name()
                    .to_str()?
                    .strip_prefix("run-")?
                    .parse::<u64>()
                    .ok()?,
                e.path(),
            ))
        })
        .collect::<Vec<_>>();
    runs.sort_unstable();
    for (_, old) in runs.into_iter().rev().skip(20) {
        let _ = fs::remove_dir_all(old);
    }
    Ok(())
}

fn top_targets(topic: &str, rows: &[&AuditFindingRecord]) -> String {
    use std::cmp::Reverse;

    let mut ranks = BTreeMap::new();
    for row in rows {
        if topic == "evidence" {
            let file = row.file.as_deref().unwrap();
            let sole = row.detail["sole"].as_u64().unwrap();
            let entities = row.detail["entities"].as_u64().unwrap();
            ranks.insert(file, (sole, entities));
        } else {
            let target = row.entity.as_deref().unwrap_or(&row.id);
            ranks.entry(target).or_insert((0, 0)).0 += 1;
        }
    }
    let mut targets = ranks.into_iter().collect::<Vec<_>>();
    targets.sort_by_key(|&(target, rank)| (Reverse(rank), target));
    targets
        .into_iter()
        .take(3)
        .map(|(target, (count, _))| {
            if topic == "evidence" {
                format!("{target} (sole={count})")
            } else if count > 1 {
                format!("{target} ({count})")
            } else {
                target.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

struct View<'a> {
    card: &'a Scorecard,
    topics: Topics<'a>,
    run: &'a Run,
    delta: bool,
    unchanged: bool,
    evidence: bool,
}
impl<'a> View<'a> {
    fn new(card: &'a Scorecard, filter: &DepthSlice, all: bool, unchanged: bool) -> Self {
        let mut topics = Topics::new();
        for f in card.open.values() {
            topics.entry(&f.topic).or_default().push(f);
        }
        let run = card.trajectory.last().unwrap();
        Self {
            card,
            topics,
            run,
            delta: run.run > 1 && !all && !unchanged,
            unchanged,
            evidence: filter.file.is_some() && filter.only.contains(&crate::DepthBucket::Evidence),
        }
    }
    fn remaining(&self) -> usize {
        self.card
            .open
            .keys()
            .filter(|id| !self.card.new.contains(*id))
            .count()
    }
    fn render(&self, spill: Option<&Path>) -> Result<String> {
        use std::fmt::Write as _;
        let r = self.run;
        let c = self.card;
        let mut text = String::new();
        if self.delta {
            let prev = &c.trajectory[c.trajectory.len() - 2];
            let new = c.open.len() - self.remaining();
            writeln!(
                text,
                "AUDIT #{} | -{} resolved | +{new} new | {} kept | {} open | errors={} warnings={}",
                r.run,
                r.resolved,
                c.kept.len(),
                c.open.len(),
                r.errors,
                r.warnings
            )?;
            write!(text, "{}", r.density)?;
            let d = &r.density;
            let p = &prev.density;
            for (label, a, b) in [
                ("entities", d.entities, p.entities),
                (
                    "edges/entity",
                    d.edges_per_entity_tenths,
                    p.edges_per_entity_tenths,
                ),
                ("words/stmt", d.avg_statement_words, p.avg_statement_words),
                (
                    "ops typed",
                    d.operations_with_typed_edges,
                    p.operations_with_typed_edges,
                ),
                ("ops", d.operations, p.operations),
                (
                    "prose-only",
                    d.prose_only_operations,
                    p.prose_only_operations,
                ),
            ] {
                if a != b {
                    let delta = a as i64 - b as i64;
                    if label == "edges/entity" {
                        write!(text, " | {:+.1} {label}", delta as f64 / 10.)?;
                    } else {
                        write!(text, " | {delta:+} {label}")?;
                    }
                }
            }
            writeln!(text)?;
            if r.coverage_modeled < prev.coverage_modeled {
                writeln!(
                    text,
                    "[!] COVERAGE DROPPED: {} -> {}",
                    prev.coverage_modeled, r.coverage_modeled
                )?;
            }
            writeln!(text, "NEW (+{new})")?;
            for f in c
                .open
                .values()
                .filter(|f| c.new.contains(&f.id))
                .take(if spill.is_some() { 10 } else { usize::MAX })
            {
                writeln!(text, "  {} | {}", f.id, f.summary)?;
            }
            if !c.stale.is_empty() {
                writeln!(text, "STALE KEEPS REOPENED ({})", c.stale.len())?;
                for id in c
                    .stale
                    .iter()
                    .take(if spill.is_some() { 10 } else { usize::MAX })
                {
                    writeln!(text, "  {id}")?;
                }
            }
            writeln!(text, "RESOLVED (-{})", r.resolved)?;
            for (_, id) in c.resolved.iter().filter(|(n, _)| *n == r.run).take(10) {
                writeln!(text, "  {id}")?;
            }
            if r.resolved > 10 {
                writeln!(text, "+{} more", r.resolved - 10)?;
            }
            write!(text, "REMAINING OPEN ({})", self.remaining())?;
            for (topic, rows) in &self.topics {
                let count = rows.iter().filter(|f| !c.new.contains(&f.id)).count();
                if count > 0 {
                    write!(text, " {topic}({count})")?;
                }
            }
            writeln!(text)?;
            if let Some(path) = spill {
                writeln!(text, "  {}/", path.display())?;
            } else {
                for f in c.open.values().filter(|f| !c.new.contains(&f.id)) {
                    writeln!(text, "  {} | {}", f.id, f.summary)?;
                }
            }
            writeln!(
                text,
                "NEXT  `ael audit --all` | `ael audit --only <topic>` | `ael audit report`"
            )?;
            return Ok(text);
        }
        writeln!(
            text,
            "AUDIT #{}{} | open={} | kept={} | errors={} warnings={}\n{}",
            r.run,
            if self.unchanged { " (unchanged)" } else { "" },
            c.open.len(),
            c.kept.len(),
            r.errors,
            r.warnings,
            r.density
        )?;
        if let Some(path) = spill {
            writeln!(
                text,
                "TOPICS (spilled -> {}/; JSONL fields: id, fingerprint, topic, slug, entity, component, file, field, summary, detail)",
                path.display()
            )?;
            for (topic, rows) in &self.topics {
                let top = top_targets(topic, rows);
                writeln!(
                    text,
                    "  {topic:<10} {:>4} open -> {topic}.jsonl | top: {top}",
                    rows.len()
                )?;
            }
            writeln!(
                text,
                "NEXT  `ael audit --only <topic>` | `ael audit keep <id> --reason \"...\"` | `ael audit report`"
            )?;
        } else {
            for (topic, rows) in &self.topics {
                let guidance = match *topic {
                    "prose" => "Keep caller-visible names and bind implementation details.",
                    "density" => "Keep one claim per guarantee. Link related facts.",
                    "architecture" => "Review ownership and operation boundaries.",
                    "evidence" => "Compare each claim with the assertion and its limits.",
                    "config" => "Check which settings qualify outcomes.",
                    "state" => "Check phase reachability and transitions.",
                    _ => unreachable!(),
                };
                writeln!(text, "[{topic}] ({}) — {guidance}", rows.len())?;
                let mut kinds = BTreeSet::new();
                for f in rows {
                    writeln!(text, "  {} | {}", f.id, f.summary)?;
                    if *topic == "prose"
                        && let Some(key) = &f.entity
                    {
                        kinds.insert(
                            key.parse::<ael_model::EntityKey>()
                                .expect("entity key")
                                .kind,
                        );
                    }
                    if self.evidence
                        && let DepthAdvisory::FileVerifier { claims, .. } =
                            serde_json::from_value(f.detail.clone())?
                    {
                        for claim in claims {
                            writeln!(text, "    {claim}")?;
                        }
                    }
                }
                for kind in kinds {
                    writeln!(text, "  {kind}: {}", relations(kind))?;
                }
            }
            writeln!(
                text,
                "NEXT  fix spec and re-run `ael audit`, or `ael audit keep <id> --reason \"...\"`"
            )?;
        }
        Ok(text)
    }
}
