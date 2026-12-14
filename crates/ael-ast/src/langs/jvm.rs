//! Shared JVM routing. Adapters supply canonical package and declaration names.
//! Keep all providers of a name because module classpaths are unknown.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use crate::model::SymbolSpan;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Target {
    Type(String),
    Package(String),
}

fn targets(spans: &[SymbolSpan]) -> impl Iterator<Item = Target> {
    spans
        .iter()
        .filter(|s| s.kind().is_type())
        .flat_map(|span| {
            [
                Target::Type(span.canonical_name().into_owned()),
                Target::Package(span.module_path.clone()),
            ]
        })
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PackageIndex {
    providers: BTreeMap<Target, BTreeSet<String>>,
}

impl PackageIndex {
    pub(crate) fn insert(&mut self, file: &str, spans: &[SymbolSpan]) {
        for target in targets(spans) {
            self.providers
                .entry(target)
                .or_default()
                .insert(file.to_owned());
        }
    }

    pub(crate) fn remove(&mut self, file: &str, spans: &[SymbolSpan]) {
        for target in targets(spans) {
            if let Entry::Occupied(mut entry) = self.providers.entry(target) {
                entry.get_mut().remove(file);
                if entry.get().is_empty() {
                    entry.remove();
                }
            }
        }
    }

    pub(crate) fn resolve(&self, from: &str, target: Target) -> Vec<String> {
        let include_tests = test_source(from);
        self.providers
            .get(&target)
            .into_iter()
            .flatten()
            .filter(|file| include_tests || !test_source(file))
            .cloned()
            .collect()
    }
}

fn test_source(file: &str) -> bool {
    file.starts_with("src/test/") || file.contains("/src/test/")
}
