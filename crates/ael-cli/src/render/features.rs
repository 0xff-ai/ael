use super::md_cell;
use ael_model::FeatureSpec;
use std::fmt::Write as _;

pub fn features(features: &[FeatureSpec]) -> String {
    let mut table = String::from(
        "| Feature | Kind | Maturity | Default | Enabled |\n| --- | --- | --- | --- | --- |\n",
    );
    for feature in features {
        writeln!(
            table,
            "| {} | {} | {} | {} | {} |",
            md_cell(&feature.id),
            feature.kind,
            feature.maturity,
            feature.default_enabled,
            feature.enabled
        )
        .unwrap();
    }
    table
}
