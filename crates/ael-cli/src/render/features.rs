use super::md_cell;
use ael_model::{FeatureSpec, ImportPrecisionKind};
use std::fmt::Write as _;

fn human_import_precision(precision: ImportPrecisionKind) -> &'static str {
    match precision {
        ImportPrecisionKind::SymbolReexport => "symbol + re-export",
        ImportPrecisionKind::Symbol => "symbol",
        ImportPrecisionKind::File => "file-level",
        ImportPrecisionKind::TransitiveInclude => "transitive include",
        ImportPrecisionKind::None => "no import resolution",
    }
}

/// Compact one-line fidelity and active-language import-precision summary for `ael scan`.
pub(super) fn scan_fidelity(fidelity: &ael_engine::IndexFidelity) -> String {
    use itertools::Itertools as _;
    let limits = &fidelity.language_limits;
    if limits.is_empty() {
        return "**Fidelity:** no active languages".into();
    }
    let imports = limits
        .iter()
        .map(|l| {
            format!(
                "{} ({})",
                l.language,
                human_import_precision(l.import_precision)
            )
        })
        .join(", ");
    let state = if fidelity.partial { "partial" } else { "clean" };
    format!("**Fidelity:** {state} — {imports}")
}

pub fn features(features: &[FeatureSpec]) -> String {
    let mut table = String::from(
        "| Feature | Kind | Maturity | Default | Enabled | Import precision | Known limits |\n| --- | --- | --- | --- | --- | --- | --- |\n",
    );
    for feature in features {
        let (precision, limits) = match &feature.capabilities {
            Some(caps) => (
                caps.import_precision.to_string(),
                if caps.known_limits.is_empty() {
                    "—".to_owned()
                } else {
                    caps.known_limits.join("; ")
                },
            ),
            None => ("—".to_owned(), "—".to_owned()),
        };
        writeln!(
            table,
            "| {} | {} | {} | {} | {} | {} | {} |",
            md_cell(&feature.id),
            feature.kind,
            feature.maturity,
            feature.default_enabled,
            feature.enabled,
            md_cell(&precision),
            md_cell(&limits),
        )
        .unwrap();
    }
    table
}
