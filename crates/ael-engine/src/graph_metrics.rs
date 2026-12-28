//! Shared directed dependency-graph metrics (degrees, instability, Tarjan SCC cycles)
//! and file-pair helpers used by `scan` and `vet`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Granularity of an observed import edge between two components or groups.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    strum::Display,
    strum::AsRefStr,
    schemars::JsonSchema,
)]
pub enum EdgePrecision {
    #[serde(rename = "file-level")]
    #[strum(serialize = "file-level")]
    FileLevel,
    #[serde(rename = "file-level (direct-include on C)")]
    #[strum(serialize = "file-level (direct-include on C)")]
    FileLevelDirectIncludeC,
}

impl EdgePrecision {
    #[must_use]
    pub const fn for_c_presence(has_transitive_includes: bool) -> Self {
        if has_transitive_includes {
            Self::FileLevelDirectIncludeC
        } else {
            Self::FileLevel
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        self.as_ref()
    }
}

impl PartialEq<str> for EdgePrecision {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for EdgePrecision {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// Round `num / den` to two decimal places (`0.0` when `den == 0`).
#[must_use]
pub(crate) fn round_hundredths(num: usize, den: usize) -> f64 {
    if den == 0 {
        0.0
    } else {
        (num as f64 / den as f64 * 100.0).round() / 100.0
    }
}

/// Robert C. Martin instability metric `fan_out / (fan_in + fan_out)` rounded to hundredths.
#[must_use]
pub(crate) fn instability(fan_in: usize, fan_out: usize) -> f64 {
    round_hundredths(fan_out, fan_in + fan_out)
}

pub(crate) fn file_pair(a: &str, b: &str) -> (String, String) {
    (a.min(b).to_owned(), a.max(b).to_owned())
}

/// Directed edges between internal nodes only. Both `scan` and `vet` use the
/// same graph for cycle membership, edge counts, and fan-in/fan-out.
pub(crate) struct DependencyGraph<'a>(petgraph::graphmap::DiGraphMap<&'a str, ()>);

impl<'a> DependencyGraph<'a> {
    pub fn new(
        nodes: &'a BTreeSet<String>,
        edges: impl Iterator<Item = &'a (String, String)>,
    ) -> Self {
        let mut graph = petgraph::graphmap::DiGraphMap::new();
        for (from, to) in edges {
            if nodes.contains(from) && nodes.contains(to) {
                graph.add_edge(from.as_str(), to.as_str(), ());
            }
        }
        Self(graph)
    }

    pub fn degrees(&self, node: &'a str) -> (usize, usize) {
        (
            self.0.neighbors_directed(node, petgraph::Incoming).count(),
            self.0.neighbors(node).count(),
        )
    }

    pub fn cycles(&self) -> Vec<(Vec<String>, usize)> {
        let mut cycles = Vec::new();
        for mut members in petgraph::algo::tarjan_scc(&self.0) {
            if members.len() < 2 {
                continue;
            }
            members.sort_unstable();
            let edges = members
                .iter()
                .flat_map(|node| self.0.neighbors(node))
                .filter(|other| members.binary_search(other).is_ok())
                .count();
            cycles.push((
                members.into_iter().map(str::to_owned).collect::<Vec<_>>(),
                edges,
            ));
        }
        cycles.sort_by(|(a, _), (b, _)| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        cycles
    }
}
