use crate::{
    AuditAction, AuditArgs, CheckFlags, CliCheckRequest, DepthSlice, call_or_local, component_id,
    daemon::client::{ensure_runtime_dir, runtime_dir_for},
    spill::{prune_entries, write_jsonl_atomic},
    write_json,
};
use ael_engine::session::{DensityMetrics, DepthAdvisory, relations};
use ael_model::{Rule, Severity};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs::{self, File, OpenOptions},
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
    pub detail: DepthAdvisory,
}

impl AuditFindingRecord {
    fn from_advisory(advisory: &DepthAdvisory, fingerprint: String) -> Self {
        let subjects = advisory.subjects();
        let entity = subjects.first().map(ToString::to_string);
        let component = subjects
            .first()
            .and_then(|key| component_id(key))
            .map(str::to_owned);
        let file = match advisory {
            DepthAdvisory::FileVerifier { file, .. } => Some(file.clone()),
            _ => None,
        };
        let field = match advisory {
            DepthAdvisory::SymbolInProse { field, .. }
            | DepthAdvisory::ChangeSymbolInProse { field, .. }
            | DepthAdvisory::UnqualifiedUniversal { field, .. }
            | DepthAdvisory::DuplicateClaim {
                source_field: field,
                ..
            } => Some(field.clone()),
            _ => None,
        };
        let summary = match advisory {
            DepthAdvisory::SymbolInProse { symbols, .. }
            | DepthAdvisory::ChangeSymbolInProse { symbols, .. } => symbols.join(", "),
            _ => advisory.to_string(),
        };
        Self {
            id: advisory.finding_id(),
            fingerprint,
            topic: advisory.topic().into(),
            slug: advisory.slug().into(),
            entity,
            component,
            file,
            field,
            summary,
            detail: advisory.clone(),
        }
    }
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
                    let Some(f) = next.get(id) else {
                        return false;
                    };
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
                    open: self.open.len().saturating_sub(self.kept.len()),
                    kept: self.kept.len(),
                    resolved: self.resolved.len() - before,
                    new: self.new.len(),
                });
            }
        }
    }

    fn write_report(&self, out: &mut impl Write, json: bool, pretty: bool) -> Result<()> {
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

fn now_ms() -> Result<u64> {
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
    let compile_failed = report.diagnostics().iter().any(|d| {
        d.severity == Severity::Error
            && matches!(d.rule, Rule::ModelSchema | Rule::ModelImportIsolation)
    });
    let Some(eval) = report.evaluated().filter(|_| !compile_failed) else {
        eprintln!("{}", report.render_text());
        return Ok(None);
    };
    let findings = eval
        .depth
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|a| {
            let fp = eval.finding_fingerprints[&a.finding_id()].clone();
            AuditFindingRecord::from_advisory(a, fp)
        })
        .collect();
    Ok(Some(AuditEvent::Scan {
        run,
        ts_ms: now_ms()?,
        entities: eval.entities,
        errors: report.error_count(),
        warnings: report.warning_count(),
        coverage_modeled: eval.coverage.modeled_public_symbols,
        coverage_total: eval.coverage.total_public_symbols,
        density: eval.density.clone(),
        findings,
    }))
}

fn load_scorecard(dir: &Path, read_only: bool) -> Result<(Scorecard, Option<File>)> {
    let path = dir.join("events.jsonl");
    let file = if read_only {
        path.exists().then(|| File::open(&path)).transpose()?
    } else {
        ensure_runtime_dir(dir)?;
        Some(
            OpenOptions::new()
                .read(true)
                .append(true)
                .create(true)
                .mode(0o600)
                .open(&path)?,
        )
    };
    let mut card = Scorecard::default();
    if let Some(f) = &file {
        if read_only {
            f.lock_shared()?;
        } else {
            f.lock()?;
        }
        for line in BufReader::new(f).lines() {
            card.apply(serde_json::from_str(&line?)?);
        }
    }
    Ok((card, file))
}

fn append(log: &mut File, event: &AuditEvent) -> Result<()> {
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
    if let Some(AuditAction::Keep { reason, .. }) = &args.action
        && reason.chars().filter(|c| !c.is_whitespace()).count() < 12
    {
        return usage("reason needs at least 12 non-whitespace characters");
    }
    let dir = runtime_dir_for(&root.canonicalize()?).join("audit");
    if matches!(args.action, Some(AuditAction::Reset)) {
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        return Ok(ExitCode::SUCCESS);
    }

    let read_only = matches!(args.action, Some(AuditAction::Report { .. }));
    let (mut card, log) = load_scorecard(&dir, read_only)?;

    if let Some(AuditAction::Report { out: dest, output }) = args.action {
        card.open.retain(|id, _| !card.kept.contains_key(id));
        match dest {
            Some(path) => {
                card.write_report(&mut File::create(path)?, output.json, output.pretty)?
            }
            None => card.write_report(out, output.json, output.pretty)?,
        }
        return Ok(ExitCode::SUCCESS);
    }

    let mut log = log.expect("writable audit log");
    let filter = DepthSlice {
        only: args.only,
        kind: args.kind,
        file: args.file,
        component: args.component,
        all_prose: args.all_prose,
    };
    let sliced = filter.is_filtered();
    let needs_scan = match &args.action {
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
                    ts_ms: now_ms()?,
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
                    ts_ms: now_ms()?,
                    finding_id,
                },
            )?;
        }
        None => {
            card.open.retain(|id, f| {
                !card.kept.contains_key(id)
                    && (filter.all_prose || !f.detail.is_heuristic())
                    && filter.matches(&f.detail)
            });
            if args.output.json {
                write_json(out, &card, args.output.pretty)?;
            } else {
                let view = View::new(&card, &filter, args.all || sliced, unchanged);
                let inline = view.render(None);
                let spill_delta =
                    args.overflow.allows_spill() && view.delta && view.remaining() > 25;
                if args.overflow.should_spill(&inline) || spill_delta {
                    let run_dir = dir.join(format!("run-{}", view.run.run));
                    spill_topics(&dir, &run_dir, &view.topics)?;
                    write!(out, "{}", view.render(Some(&run_dir)))?;
                } else {
                    write!(out, "{inline}")?;
                }
            }
        }
        Some(AuditAction::Report { .. } | AuditAction::Reset) => unreachable!(),
    }
    Ok(ExitCode::SUCCESS)
}

type Topics<'a> = BTreeMap<&'a str, Vec<&'a AuditFindingRecord>>;

fn spill_topics(dir: &Path, run_dir: &Path, topics: &Topics) -> Result<()> {
    ensure_runtime_dir(run_dir)?;
    for (topic, findings) in topics {
        write_jsonl_atomic(run_dir, &run_dir.join(format!("{topic}.jsonl")), findings)?;
    }
    let runs = fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| {
            let n = e
                .file_name()
                .to_str()?
                .strip_prefix("run-")?
                .parse::<u64>()
                .ok()?;
            Some((n, e.path()))
        })
        .collect();
    prune_entries(runs, true);
    Ok(())
}

fn top_targets(topic: &str, rows: &[&AuditFindingRecord]) -> String {
    let mut ranks = BTreeMap::new();
    for row in rows {
        if let DepthAdvisory::FileVerifier {
            file,
            sole,
            entities,
            ..
        } = &row.detail
        {
            ranks.insert(file.as_str(), (*sole, *entities));
        } else {
            let target = row.entity.as_deref().unwrap_or(&row.id);
            ranks.entry(target).or_insert((0, 0)).0 += 1;
        }
    }
    let mut targets: Vec<_> = ranks.into_iter().collect();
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

fn topic_guidance(topic: &str) -> &'static str {
    match topic {
        "prose" => "Keep caller-visible names and bind implementation details.",
        "density" => "Keep one claim per guarantee. Link related facts.",
        "architecture" => "Review ownership and operation boundaries.",
        "evidence" => "Compare each claim with the assertion and its limits.",
        "config" => "Check which settings qualify outcomes.",
        "state" => "Check phase reachability and transitions.",
        _ => "",
    }
}

fn write_density_deltas(out: &mut String, cur: &DensityMetrics, prev: &DensityMetrics) {
    for (label, a, b) in [
        ("entities", cur.entities, prev.entities),
        (
            "edges/entity",
            cur.edges_per_entity_tenths,
            prev.edges_per_entity_tenths,
        ),
        (
            "words/stmt",
            cur.avg_statement_words,
            prev.avg_statement_words,
        ),
        (
            "ops typed",
            cur.operations_with_typed_edges,
            prev.operations_with_typed_edges,
        ),
        ("ops", cur.operations, prev.operations),
        (
            "prose-only",
            cur.prose_only_operations,
            prev.prose_only_operations,
        ),
    ] {
        if a != b {
            let delta = a as i64 - b as i64;
            if label == "edges/entity" {
                let _ = write!(out, " | {:+.1} {label}", delta as f64 / 10.);
            } else {
                let _ = write!(out, " | {delta:+} {label}");
            }
        }
    }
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
        let run = card.trajectory.last().expect("at least one scan");
        Self {
            card,
            topics,
            run,
            delta: run.run > 1 && !all && !unchanged,
            unchanged,
            evidence: filter.is_evidence_file(),
        }
    }

    fn remaining(&self) -> usize {
        self.card
            .open
            .keys()
            .filter(|id| !self.card.new.contains(*id))
            .count()
    }

    fn render(&self, spill: Option<&Path>) -> String {
        if self.delta {
            self.render_delta(spill)
        } else {
            self.render_full(spill)
        }
    }

    fn render_delta(&self, spill: Option<&Path>) -> String {
        let (r, c) = (self.run, self.card);
        let prev = &c.trajectory[c.trajectory.len() - 2];
        let new = c.open.len() - self.remaining();
        let cap = if spill.is_some() { 10 } else { usize::MAX };
        let mut text = String::new();
        let _ = writeln!(
            text,
            "AUDIT #{} | -{} resolved | +{new} new | {} kept | {} open | errors={} warnings={}",
            r.run,
            r.resolved,
            c.kept.len(),
            c.open.len(),
            r.errors,
            r.warnings
        );
        let _ = write!(text, "{}", r.density);
        write_density_deltas(&mut text, &r.density, &prev.density);
        text.push('\n');
        if r.coverage_modeled < prev.coverage_modeled {
            let _ = writeln!(
                text,
                "[!] COVERAGE DROPPED: {} -> {}",
                prev.coverage_modeled, r.coverage_modeled
            );
        }
        let _ = writeln!(text, "NEW (+{new})");
        for f in c.open.values().filter(|f| c.new.contains(&f.id)).take(cap) {
            let _ = writeln!(text, "  {} | {}", f.id, f.summary);
        }
        if !c.stale.is_empty() {
            let _ = writeln!(text, "STALE KEEPS REOPENED ({})", c.stale.len());
            for id in c.stale.iter().take(cap) {
                let _ = writeln!(text, "  {id}");
            }
        }
        let _ = writeln!(text, "RESOLVED (-{})", r.resolved);
        for (_, id) in c.resolved.iter().filter(|(n, _)| *n == r.run).take(10) {
            let _ = writeln!(text, "  {id}");
        }
        if r.resolved > 10 {
            let _ = writeln!(text, "+{} more", r.resolved - 10);
        }
        let _ = write!(text, "REMAINING OPEN ({})", self.remaining());
        for (topic, rows) in &self.topics {
            let count = rows.iter().filter(|f| !c.new.contains(&f.id)).count();
            if count > 0 {
                let _ = write!(text, " {topic}({count})");
            }
        }
        text.push('\n');
        if let Some(path) = spill {
            let _ = writeln!(text, "  {}/", path.display());
        } else {
            for f in c.open.values().filter(|f| !c.new.contains(&f.id)) {
                let _ = writeln!(text, "  {} | {}", f.id, f.summary);
            }
        }
        let _ = writeln!(
            text,
            "NEXT  `ael audit --all` | `ael audit --only <topic>` | `ael audit report`"
        );
        text
    }

    fn render_full(&self, spill: Option<&Path>) -> String {
        let (r, c) = (self.run, self.card);
        let mut text = String::new();
        let _ = writeln!(
            text,
            "AUDIT #{}{} | open={} | kept={} | errors={} warnings={}\n{}",
            r.run,
            if self.unchanged { " (unchanged)" } else { "" },
            c.open.len(),
            c.kept.len(),
            r.errors,
            r.warnings,
            r.density
        );
        if let Some(path) = spill {
            let _ = writeln!(
                text,
                "TOPICS (spilled -> {}/; JSONL fields: id, fingerprint, topic, slug, entity, component, file, field, summary, detail)",
                path.display()
            );
            for (topic, rows) in &self.topics {
                let _ = writeln!(
                    text,
                    "  {topic:<10} {:>4} open -> {topic}.jsonl | top: {}",
                    rows.len(),
                    top_targets(topic, rows)
                );
            }
            let _ = writeln!(
                text,
                "NEXT  `ael audit --only <topic>` | `ael audit keep <id> --reason \"...\"` | `ael audit report`"
            );
            return text;
        }
        for (topic, rows) in &self.topics {
            let _ = writeln!(
                text,
                "[{topic}] ({}) — {}",
                rows.len(),
                topic_guidance(topic)
            );
            let mut kinds = BTreeSet::new();
            for f in rows {
                let _ = writeln!(text, "  {} | {}", f.id, f.summary);
                if *topic == "prose"
                    && let Some(entity) = f.detail.primary_entity()
                {
                    kinds.insert(entity.kind);
                }
                if self.evidence
                    && let DepthAdvisory::FileVerifier { claims, .. } = &f.detail
                {
                    for claim in claims {
                        let _ = writeln!(text, "    {claim}");
                    }
                }
            }
            for kind in kinds {
                let _ = writeln!(text, "  {kind}: {}", relations(kind));
            }
        }
        let _ = writeln!(
            text,
            "NEXT  fix spec and re-run `ael audit`, or `ael audit keep <id> --reason \"...\"`"
        );
        text
    }
}
