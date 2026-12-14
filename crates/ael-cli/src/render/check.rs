use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use ael_engine::{
    CheckOutcome, CheckReport,
    session::{binding_guidance, split_reexport_location},
};
use ael_model::{AgentDiagnostic, EntityKey, Rule, Severity, UnusedWaiver, WaivedDiagnostic};
use askama::Template;
use itertools::Itertools as _;

/// Render a concise, human-readable text report for the CLI.
#[must_use]
pub fn check(report: &CheckReport) -> String {
    let tpl = match &report.outcome {
        CheckOutcome::ReadonlySpecBlocked { diagnostics } => CheckTemplate {
            entities: 0,
            active_changes: 0,
            error_count: report.error_count(),
            warning_count: report.warning_count(),
            waived: &[],
            unused_waivers: &[],
            coverage_line: None,
            verifiers_line: None,
            diagnostics: diagnostics
                .iter()
                .map(DiagnosticTextView::from_diag)
                .collect(),
        },
        CheckOutcome::Evaluated(eval) => {
            let coverage_line = (!eval.coverage_label.is_empty())
                .then(|| {
                    (eval.coverage.modeled_public_symbols * 100)
                        .checked_div(eval.coverage.total_public_symbols)
                        .map(|pct| {
                            format!(
                                "{}/{} {} ({pct}%)",
                                eval.coverage.modeled_public_symbols,
                                eval.coverage.total_public_symbols,
                                eval.coverage_label
                            )
                        })
                })
                .flatten();
            let verifiers_line = (eval.total_verifiers > 0).then(|| {
                format!(
                    "{}/{} anchors resolved (not executed; run your test suite)",
                    eval.resolved_verifiers, eval.total_verifiers
                )
            });
            CheckTemplate {
                entities: eval.entities,
                active_changes: eval.active_changes.len(),
                error_count: report.error_count(),
                warning_count: report.warning_count(),
                waived: &eval.change_report.waived,
                unused_waivers: &eval.change_report.unused_waivers,
                coverage_line,
                verifiers_line,
                diagnostics: diagnostic_text_views(&eval.diagnostics),
            }
        }
    };
    let mut rendered = super::render_with_newline(tpl);
    if let Some(depth) = report.evaluated().and_then(|eval| eval.depth.as_deref()) {
        for advisory in depth {
            let _ = writeln!(rendered, "  [advisory] {advisory}");
        }
    }
    if !report.passed() && report.shown_passed() {
        rendered
            .push_str("note: the full workspace check failed. Only new diagnostics are shown.\n");
    }
    rendered
}

#[derive(Template)]
#[template(path = "check.txt", escape = "none")]
struct CheckTemplate<'a> {
    entities: usize,
    active_changes: usize,
    error_count: usize,
    warning_count: usize,
    waived: &'a [WaivedDiagnostic],
    unused_waivers: &'a [UnusedWaiver],
    coverage_line: Option<String>,
    verifiers_line: Option<String>,
    diagnostics: Vec<DiagnosticTextView<'a>>,
}

struct GoverningDecisionView<'a> {
    key: &'a EntityKey,
    statement: &'a str,
    rationale: &'a str,
    rejected: Option<String>,
}

struct DiagnosticTextView<'a> {
    severity: Severity,
    rule: Rule,
    message: Cow<'a, str>,
    loc: Option<String>,
    binding_guidance: Option<&'a str>,
    witness: Option<String>,
    hint: Option<String>,
    governing_decisions: Vec<GoverningDecisionView<'a>>,
    fix_in_code: &'a str,
    escalate_hint: &'a str,
    doc: &'a str,
}

impl<'a> DiagnosticTextView<'a> {
    fn from_diag(d: &'a AgentDiagnostic) -> Self {
        let (message, binding_guidance) = binding_guidance(d);
        let governing_decisions = if d.rule == Rule::LockNeedsUpdate {
            Vec::new()
        } else {
            d.governing_decisions
                .iter()
                .map(|dec| GoverningDecisionView {
                    key: &dec.key,
                    statement: &dec.statement,
                    rationale: &dec.rationale,
                    rejected: (!dec.rejected_alternatives.is_empty()).then(|| {
                        dec.rejected_alternatives
                            .iter()
                            .map(|(k, v)| format!("{k}: {v}"))
                            .join("; ")
                    }),
                })
                .collect()
        };
        Self {
            severity: d.severity,
            rule: d.rule,
            message: Cow::Borrowed(message),
            loc: d
                .loc
                .as_ref()
                .map(|l| format!("{}:{}", l.file.display(), l.line)),
            binding_guidance,
            witness: None,
            hint: None,
            governing_decisions,
            fix_in_code: &d.fix_in_code,
            escalate_hint: &d.escalate_hint,
            doc: &d.doc,
        }
    }
}

struct RoutedForbid<'a> {
    source: &'a EntityKey,
    target: &'a str,
    route: &'a str,
    line: &'a str,
    origin: &'a str,
    file: &'a str,
}

impl<'a> RoutedForbid<'a> {
    fn from_diag(diag: &'a AgentDiagnostic) -> Option<Self> {
        if diag.rule != Rule::ArchForbiddenDep {
            return None;
        }
        let source = diag.entity.as_ref()?;
        let file = diag.loc.as_ref()?.file.to_str()?;
        // The resolver emits this suffix only for a proven re-export hop. Its coordinates
        // survive daemon transport and waiver / baseline filtering with the diagnostic.
        let (import, _) = diag.message.split_once("), which is forbidden by `")?;
        let (before, route, line, after) = split_reexport_location(import)?;
        let (_, target) = before.rsplit_once("` (")?;
        let origin = after.strip_suffix('`')?;
        Some(Self {
            source,
            target,
            route,
            line,
            origin,
            file,
        })
    }

    fn key(&self) -> (&'a EntityKey, &'a str, &'a str) {
        (self.source, self.target, self.route)
    }
}

fn diagnostic_text_views(diagnostics: &[AgentDiagnostic]) -> Vec<DiagnosticTextView<'_>> {
    let routes: Vec<_> = diagnostics.iter().map(RoutedForbid::from_diag).collect();
    let mut files_by_route = BTreeMap::<_, BTreeSet<_>>::new();
    for route in routes.iter().flatten() {
        files_by_route
            .entry(route.key())
            .or_default()
            .insert(route.file);
    }
    let mut emitted = BTreeSet::new();
    diagnostics.iter().zip(routes).filter_map(|(diag, route)| {
        let Some((route, count)) = route
            .map(|route| {
                let count = files_by_route[&route.key()].len();
                (route, count)
            })
            .filter(|(_, count)| *count > 1)
        else {
            return Some(DiagnosticTextView::from_diag(diag));
        };
        if !emitted.insert(route.key()) {
            return None;
        }
        let mut view = DiagnosticTextView::from_diag(diag);
        view.message = format!(
            "{} -> {} ({count} files via {})",
            route.source, route.target, route.route,
        ).into();
        view.witness = Some(format!(
            "{} -> {}:{} -> {}", route.file, route.route, route.line, route.origin,
        ));
        view.hint = Some(format!(
            "Conflicts with shared header/barrel `{}`; narrow the include/re-export or remove this import forbid.",
            route.route,
        ));
        view.loc = None;
        view.fix_in_code = "";
        view.escalate_hint = "";
        Some(view)
    }).collect()
}
