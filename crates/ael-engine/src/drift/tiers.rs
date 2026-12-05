//! Public-symbol coverage summaries and default production ignore filter.

use ael_ast::IgnoreFilter;
use serde::{Deserialize, Serialize};

/// Repo-relative path globs excluded from production drift indexing by default.
///
/// Tests and benchmarks remain indexed repo-wide in [`ael_ast::VerificationIndex`] so
/// `impl.Bind.verified_by` targets still resolve cleanly without configuration.
pub const DEFAULT_PRODUCTION_IGNORES: &[&str] = &[
    "tests/**",
    "**/tests/**",
    "test/**",
    "**/test/**",
    "benches/**",
    "**/benches/**",
    "bench/**",
    "**/bench/**",
    "examples/**",
    "**/examples/**",
    "docs/**",
    "**/docs/**",
    "**/*_test.*",
    "**/test_*.*",
    "**/*.test.*",
    "**/*.spec.*",
];

/// Combine [`DEFAULT_PRODUCTION_IGNORES`] with optional repo-specific `[ael] ignore` patterns from
/// `.ael/kcl.mod`, compiling the glob set once into an [`IgnoreFilter`].
#[must_use]
pub fn effective_ignore_filter(custom: &[String]) -> IgnoreFilter {
    let mut patterns: Vec<String> = DEFAULT_PRODUCTION_IGNORES
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    for pat in custom {
        if !patterns.contains(pat) {
            patterns.push(pat.clone());
        }
    }
    IgnoreFilter::new(patterns)
}

/// Coverage of public declarations in the indexed production source.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CoverageSummary {
    pub modeled_public_symbols: usize,
    pub total_public_symbols: usize,
}
