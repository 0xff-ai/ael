use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use ael_engine::{CheckReport, EvaluatedCheck, binding_guidance, split_reexport_location};
use ael_model::{AgentDiagnostic, EntityKey, GoverningDecision, PhaseState, Rule, Severity};
use askama::Template;

/// Render a concise, human-readable text report for the CLI.
#[must_use]
pub fn check(report: &CheckReport) -> String {
    let errors = report.error_count();
    let warnings = report.warning_count();
    let err_noun = if errors == 1 { "error" } else { "errors" };
    let warn_noun = if warnings == 1 { "warning" } else { "warnings" };
    let counts = match report.known {
        Some(known) => format!(
            "{errors} new {err_noun} ({} pre-existing suppressed), {warnings} new {warn_noun} ({} pre-existing suppressed)",
            known.errors, known.warnings
        ),
        None => format!("{errors} {err_noun}, {warnings} {warn_noun}"),
    };
    let counts = if report.known.is_none()
        && let Some(base) = report
            .evaluated()
            .and_then(|eval| eval.incremental_base.as_ref())
        && let Some(delta) = base.baseline_delta
    {
        format!(
            "{counts} | new: {} errors, {} warnings | known: {} errors, {} warnings",
            delta.new_errors, delta.new_warnings, delta.known_errors, delta.known_warnings
        )
    } else {
        counts
    };
    let heading = match report.evaluated() {
        Some(eval) => format!(
            "{} entities | {} active changes | {counts}",
            eval.entities,
            eval.active_changes.len()
        ),
        None => format!("read-only spec blocked | {counts}"),
    };
    render_findings(
        heading,
        report.evaluated(),
        report.known.is_some(),
        report
            .fidelity
            .as_ref()
            .and_then(ael_engine::IndexFidelity::warning_banner),
        &report.diagnostics().iter().collect::<Vec<_>>(),
    )
}

pub(crate) fn error_reason(heading: String, errors: Vec<&AgentDiagnostic>) -> String {
    render_findings(format!("{heading}."), None, false, None, &errors)
}

fn render_findings(
    heading: String,
    eval: Option<&EvaluatedCheck>,
    has_suppressed_known: bool,
    fidelity_banner: Option<String>,
    findings: &[&AgentDiagnostic],
) -> String {
    // Only a resolved forbidden boundary carries decisions selected from its policy.
    let decisions = findings
        .iter()
        .filter(|d| d.rule == Rule::ArchForbiddenDep)
        .flat_map(|d| &d.governing_decisions)
        .map(|d| (&d.key, d))
        .collect();
    super::render_with_newline(CheckTemplate {
        heading,
        eval,
        has_suppressed_known,
        fidelity_banner,
        decisions,
        diagnostics: diagnostic_text_views(findings),
    })
}

#[derive(Template)]
#[template(path = "check.txt", escape = "none")]
struct CheckTemplate<'a> {
    heading: String,
    eval: Option<&'a EvaluatedCheck>,
    has_suppressed_known: bool,
    fidelity_banner: Option<String>,
    diagnostics: Vec<DiagnosticTextView<'a>>,
    decisions: BTreeMap<&'a EntityKey, &'a GoverningDecision>,
}

struct DiagnosticTextView<'a> {
    severity: Severity,
    rule: Rule,
    message: Cow<'a, str>,
    loc: Option<String>,
    binding_guidance: Option<&'a str>,
    witness: Option<String>,
    hint: Option<String>,
    fix: Option<&'a str>,
    precedent: Option<&'a str>,
    ask: Option<&'a str>,
}

impl<'a> DiagnosticTextView<'a> {
    fn from_diag(d: &'a AgentDiagnostic) -> Self {
        let (message, binding_guidance) = binding_guidance(d);
        // The enriched JSON hint also lists rejected alternatives from nearby decisions.
        let ask = if d.governing_decisions.is_empty() {
            d.escalate_hint.as_str()
        } else {
            d.rule.guidance().1
        };
        let mut fix = d.fix_in_code.as_str();
        let mut precedent = None;
        if d.rule == Rule::ArchForbiddenDep
            && let Some((advice, example)) = fix.rsplit_once('\n')
            && example.starts_with("precedent: ")
        {
            fix = advice;
            precedent = Some(example);
        }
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
            fix: (!fix.is_empty()).then_some(fix),
            ask: (!ask.is_empty()).then_some(ask),
            precedent,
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

fn diagnostic_text_views<'a>(diagnostics: &[&'a AgentDiagnostic]) -> Vec<DiagnosticTextView<'a>> {
    let routes: Vec<_> = diagnostics
        .iter()
        .map(|diag| RoutedForbid::from_diag(diag))
        .collect();
    let mut files_by_route = BTreeMap::<_, BTreeSet<_>>::new();
    for route in routes.iter().flatten() {
        files_by_route
            .entry(route.key())
            .or_default()
            .insert(route.file);
    }
    let mut emitted = BTreeSet::new();
    let mut repairs = BTreeSet::new();
    let mut precedents = BTreeSet::new();
    let mut views = Vec::new();
    for (&diag, route) in diagnostics.iter().zip(routes) {
        let mut view = DiagnosticTextView::from_diag(diag);
        if let Some(route) = route {
            let count = files_by_route[&route.key()].len();
            if count > 1 {
                if !emitted.insert(route.key()) {
                    continue;
                }
                view.message = format!(
                    "{} -> {} ({count} files via {})",
                    route.source, route.target, route.route
                )
                .into();
                view.witness = Some(format!(
                    "{} -> {}:{} -> {}",
                    route.file, route.route, route.line, route.origin
                ));
            }
            view.hint = Some(format!(
                "Narrow the imports or re-exports in `{}` or import the allowed dependency directly.",
                route.route,
            ));
        }
        if !repairs.insert((diag.rule, &diag.entity, view.fix, view.ask)) {
            view.fix = None;
            view.ask = None;
        }
        view.precedent = view.precedent.filter(|p| precedents.insert(*p));
        views.push(view);
    }
    views
}
