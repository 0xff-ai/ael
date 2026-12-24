//! Markdown rendering for [`DiffImpactReport`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::{
    DiffImpactReport, ImpactEdgeOrigin, ImpactEvidenceEdge, ImpactFileRow,
    ImpactObligationsSummary, ImpactSpecState, ImpactSymbolChange, ImportEdgeDelta,
    UnmodeledChangeKind, UnmodeledChangeRow,
};
use crate::render::code_list;

fn rename_suffix(old: Option<&str>) -> String {
    old.map(|old| format!(" (from `{old}`)"))
        .unwrap_or_default()
}

/// Render a [`DiffImpactReport`] as concise Markdown.
#[must_use]
pub fn render_diff_impact_markdown(report: &DiffImpactReport) -> String {
    let mut out = String::new();
    render_header(&mut out, report);
    render_files(&mut out, &report.files);
    if let Some(summary) = &report.changed_obligations {
        render_changed_obligations(&mut out, summary);
    }
    render_symbols_and_obligations(&mut out, &report.symbols);
    render_import_edges(&mut out, "Added import edges", &report.added_import_edges);
    render_import_edges(
        &mut out,
        "Removed import edges",
        &report.removed_import_edges,
    );
    render_unmodeled_changes(&mut out, &report.unmodeled_changes);
    out
}

fn render_header(out: &mut String, report: &DiffImpactReport) {
    let _ = writeln!(out, "# Diff impact: {}..{}", report.base, report.head);
    let _ = writeln!(
        out,
        "\nSpec state: `{}` | Breaking: {} | Forbidden edge additions: {} | Broken anchors: {}",
        report.honesty.spec_state.label(),
        report.has_breaking_changes,
        report.has_forbidden_edge_additions,
        report.has_broken_anchors
    );
    if let ImpactSpecState::PartialCompile {
        base_errors,
        head_errors,
    } = &report.honesty.spec_state
    {
        if !base_errors.is_empty() {
            let _ = writeln!(out, "- Base compile errors: {}", base_errors.join("; "));
        }
        if !head_errors.is_empty() {
            let _ = writeln!(out, "- Head compile errors: {}", head_errors.join("; "));
        }
    }
    let _ = writeln!(out, "- Signatures: {}", report.honesty.signature_method);
    let availability = report
        .symbols
        .iter()
        .filter_map(|symbol| symbol.observed_importers.as_ref()?.availability)
        .next();
    if let Some(availability) = availability {
        let _ = writeln!(
            out,
            "- Importers: {} (availability: {availability})",
            report.honesty.importers_note
        );
    } else {
        let _ = writeln!(out, "- Importers: {}", report.honesty.importers_note);
    }
    for note in &report.honesty.degraded_notes {
        let _ = writeln!(out, "- Degraded: {note}");
    }
}

fn render_files(out: &mut String, files: &[ImpactFileRow]) {
    let _ = writeln!(out, "\n## Changed files ({})", files.len());
    if files.is_empty() {
        out.push_str("- None.\n");
        return;
    }
    for row in files {
        let rename = rename_suffix(row.old_path.as_deref());
        let owners = if row.owners.is_empty() {
            String::new()
        } else {
            format!(" — owners: {}", row.owners.join(", "))
        };
        let previous = if row.previous_owners.is_empty() || row.previous_owners == row.owners {
            String::new()
        } else {
            format!(" — previous owners: {}", row.previous_owners.join(", "))
        };
        let _ = writeln!(
            out,
            "- `{}`{rename} [{}] {}{owners}{previous}",
            row.path, row.status, row.class
        );
    }
}

fn render_changed_obligations(out: &mut String, summary: &ImpactObligationsSummary) {
    let _ = writeln!(
        out,
        "\n## Changed obligations ({} at head, advisory)",
        summary.touched.len()
    );
    for (status, count) in &summary.status_counts {
        let _ = write!(out, " {status} {count}");
    }
    if !summary.touched.is_empty() {
        out.push_str(" | precision");
        for (precision, count) in &summary.precision_counts {
            let _ = write!(out, " {precision} {count}");
        }
        out.push('\n');
    }
    for row in &summary.touched {
        let _ = writeln!(
            out,
            "- `{}` — {}, {} ({} verifiers, {} gaps)",
            row.entity, row.status, row.evidence_precision, row.verifier_count, row.gap_count
        );
    }
    if !summary.uncovered_paths.is_empty() {
        let _ = writeln!(
            out,
            "Uncovered paths: {}",
            code_list(summary.uncovered_paths.iter())
        );
    }
}

fn render_symbols_and_obligations(out: &mut String, symbols: &[ImpactSymbolChange]) {
    let mut unique_direct: BTreeSet<(String, String)> = BTreeSet::new();
    let mut unique_component: BTreeSet<(String, String)> = BTreeSet::new();
    let _ = writeln!(out, "\n## Changed symbols ({})", symbols.len());
    if symbols.is_empty() {
        out.push_str("- None.\n");
        return;
    }
    for symbol in symbols {
        let rename = rename_suffix(symbol.old_path.as_deref());
        let _ = writeln!(
            out,
            "\n### `{}` ({}, {}){rename}",
            symbol.symbol, symbol.kind, symbol.change
        );
        let _ = writeln!(
            out,
            "- `{}`:{} (signature_changed={}, body_changed={})",
            symbol.file, symbol.lines[0], symbol.signature_changed, symbol.body_changed
        );
        if !symbol.direct_obligations.is_empty() {
            let mut seen_targets = BTreeSet::new();
            let mut targets = Vec::new();
            for chain in &symbol.direct_obligations {
                unique_direct.insert((chain.target.clone(), render_chain_edges(&chain.edges)));
                if seen_targets.insert(chain.target.as_str()) {
                    targets.push(chain.target.as_str());
                }
            }
            let _ = writeln!(out, "- Direct obligations: {}", code_list(targets));
        }
        for chain in &symbol.component_scope_obligations {
            unique_component.insert((chain.target.clone(), render_chain_edges(&chain.edges)));
        }
        if let Some(importers) = &symbol.observed_importers {
            let _ = writeln!(
                out,
                "- Observed importers: {} production, {} test",
                importers.production_count, importers.test_count
            );
        }
    }

    for (title, obligations) in [
        ("Direct obligations", &unique_direct),
        ("Component scope obligations", &unique_component),
    ] {
        if obligations.is_empty() {
            continue;
        }
        let _ = writeln!(out, "\n## {title} ({} unique)", obligations.len());
        for (target, chain) in obligations {
            let _ = writeln!(out, "- `{target}`: {chain}");
        }
    }
}

fn render_import_edges(out: &mut String, title: &str, edges: &[ImportEdgeDelta]) {
    let _ = writeln!(out, "\n## {title} ({})", edges.len());
    if edges.is_empty() {
        out.push_str("- None.\n");
        return;
    }
    for edge in edges {
        let samples = if edge.samples.is_empty() {
            String::new()
        } else {
            format!(" — {}", edge.samples.join(", "))
        };
        let _ = writeln!(
            out,
            "- `{}` → `{}` [{}]{samples}",
            edge.from, edge.to, edge.declared_status
        );
    }
}

fn render_unmodeled_changes(out: &mut String, rows: &[UnmodeledChangeRow]) {
    let _ = writeln!(
        out,
        "\n## Unmodeled changes ({}) (advisory; unanchored ≠ unaffected)",
        rows.len()
    );
    if rows.is_empty() {
        out.push_str("- None.\n");
        return;
    }
    let mut unanchored_by_file: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for row in rows {
        if row.kind == UnmodeledChangeKind::UnanchoredSymbol
            && let Some(symbol) = row.symbol.as_deref()
        {
            unanchored_by_file
                .entry(row.file.as_str())
                .or_default()
                .push(symbol);
            continue;
        }
        let symbol = row
            .symbol
            .as_deref()
            .map(|symbol| format!(" `{symbol}`"))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "- `{}`{symbol} [{}] — {}",
            row.file, row.kind, row.reason
        );
    }
    for (file, symbols) in unanchored_by_file {
        let _ = writeln!(
            out,
            "- `{file}` [{}] ({} symbols: {} — file/component obligations may still apply)",
            UnmodeledChangeKind::UnanchoredSymbol,
            symbols.len(),
            code_list(symbols)
        );
    }
}

fn render_chain_edges(edges: &[ImpactEvidenceEdge]) -> String {
    edges
        .iter()
        .map(|edge| {
            let omit_detail = matches!(
                edge.origin,
                ImpactEdgeOrigin::DeclaredGap | ImpactEdgeOrigin::DeclaredCode
            );
            let detail = if omit_detail {
                String::new()
            } else {
                edge.detail
                    .as_deref()
                    .map(|detail| format!(" ({detail})"))
                    .unwrap_or_default()
            };
            format!("{} `{}`{detail}", edge.origin.label(), edge.target)
        })
        .collect::<Vec<_>>()
        .join(" → ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::impact::{ImpactEvidenceChain, ImpactHonesty, ImpactSymbolChangeKind};
    use crate::{DiffTarget, GitRev};
    use ael_model::views::{ImportAvailability, ObservedImportersSummaryDto};

    #[test]
    fn deduplicates_direct_and_component_obligations_and_groups_unanchored_symbols() {
        let direct = ImpactEvidenceChain {
            target: "operation.core::run".into(),
            title: None,
            statement: None,
            edges: vec![
                ImpactEvidenceEdge::new(
                    ImpactEdgeOrigin::DeclaredCode,
                    "operation.core::run",
                    Some("code anchor".into()),
                ),
                ImpactEvidenceEdge::new(
                    ImpactEdgeOrigin::DeclaredVerifier,
                    "check_run",
                    Some("Verifies search.".into()),
                ),
                ImpactEvidenceEdge::new(
                    ImpactEdgeOrigin::DeclaredGap,
                    "operation.core::run",
                    Some("Long gap essay omitted.".into()),
                ),
            ],
        };
        let component = ImpactEvidenceChain {
            target: "invariant.positive".into(),
            title: None,
            statement: None,
            edges: vec![
                ImpactEvidenceEdge::new(
                    ImpactEdgeOrigin::ComponentScope,
                    "invariant.positive",
                    Some("scoped to `component.core`".into()),
                ),
                ImpactEvidenceEdge::new(
                    ImpactEdgeOrigin::DeclaredGap,
                    "invariant.positive",
                    Some("Gap detail omitted.".into()),
                ),
            ],
        };
        let make_symbol = |name: &str| ImpactSymbolChange {
            file: "src/lib.rs".into(),
            old_path: None,
            symbol: name.into(),
            kind: "fn".into(),
            change: ImpactSymbolChangeKind::BodyChanged,
            signature_changed: false,
            body_changed: true,
            lines: [1, 1],
            old_lines: Some([1, 1]),
            direct_obligations: vec![direct.clone()],
            component_scope_obligations: vec![component.clone()],
            evidence: Vec::new(),
            observed_importers: Some(ObservedImportersSummaryDto {
                production_count: 1,
                test_count: 0,
                samples: vec!["src/app.rs:1".into()],
                note: "Import-level only.".into(),
                availability: Some(ImportAvailability::Available),
            }),
        };
        let report = DiffImpactReport {
            changed_obligations: None,
            base: GitRev::head(),
            head: DiffTarget::Worktree,
            paths: Vec::new(),
            files: Vec::new(),
            symbols: vec![
                make_symbol("alpha"),
                make_symbol("beta"),
                make_symbol("gamma"),
            ],
            added_import_edges: Vec::new(),
            removed_import_edges: Vec::new(),
            unmodeled_changes: ["alpha", "beta", "gamma"]
                .into_iter()
                .map(|sym| UnmodeledChangeRow {
                    file: "src/lib.rs".into(),
                    symbol: Some(sym.into()),
                    kind: UnmodeledChangeKind::UnanchoredSymbol,
                    reason: "unanchored".into(),
                })
                .collect(),
            has_forbidden_edge_additions: false,
            has_broken_anchors: false,
            has_breaking_changes: false,
            honesty: ImpactHonesty {
                spec_state: ImpactSpecState::BothCompiled,
                signature_method: "AST".into(),
                importers_note: "import-level only".into(),
                fidelity: None,
                degraded_notes: Vec::new(),
            },
        };

        let md = render_diff_impact_markdown(&report);
        assert!(md.contains("## Direct obligations (1 unique)"), "{md}");
        assert!(
            md.contains("## Component scope obligations (1 unique)"),
            "{md}"
        );
        assert_eq!(md.matches("- `operation.core::run`:").count(), 1, "{md}");
        assert_eq!(
            md.matches("- Direct obligations: `operation.core::run`")
                .count(),
            3,
            "{md}"
        );
        assert_eq!(md.matches("- `invariant.positive`:").count(), 1, "{md}");
        assert_eq!(md.matches("Verifies search.").count(), 1, "{md}");
        assert!(!md.contains("Long gap essay omitted."), "{md}");
        assert!(!md.contains("Gap detail omitted."), "{md}");
        assert_eq!(
            md.to_ascii_lowercase().matches("import-level only").count(),
            1,
            "{md}"
        );
        assert_eq!(md.matches("[unanchored_symbol]").count(), 1, "{md}");
        assert!(md.contains("(3 symbols: `alpha`, `beta`, `gamma`"), "{md}");
    }
}
