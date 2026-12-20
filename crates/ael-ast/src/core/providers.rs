//! Reversible name-provider tables for [`Language`](crate::core::Language) pack implementations.

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Reversible `file -> exported keys` table with lazy deterministic `key -> files` inversion.
#[derive(Debug, Clone)]
pub struct ImportProviders<K: Ord> {
    by_file: BTreeMap<String, Vec<K>>,
    by_name: OnceLock<BTreeMap<K, Vec<String>>>,
}

impl<K: Ord> Default for ImportProviders<K> {
    fn default() -> Self {
        Self {
            by_file: BTreeMap::new(),
            by_name: OnceLock::new(),
        }
    }
}

impl<K: Ord + PartialEq> PartialEq for ImportProviders<K> {
    fn eq(&self, other: &Self) -> bool {
        self.by_file == other.by_file
    }
}

impl<K: Ord + Eq> Eq for ImportProviders<K> {}

impl<K: Ord + Clone> ImportProviders<K> {
    pub fn keys(&self, file: &str) -> &[K] {
        self.by_file.get(file).map_or(&[], Vec::as_slice)
    }

    pub fn insert(&mut self, file: &str, names: Vec<K>) {
        self.by_file.insert(file.to_owned(), names);
        self.by_name.take();
    }

    pub fn remove(&mut self, file: &str) {
        if self.by_file.remove(file).is_some() {
            self.by_name.take();
        }
    }

    pub fn resolve(&self, name: &K) -> &[String] {
        let providers = self.by_name.get_or_init(|| {
            let mut map = BTreeMap::<K, Vec<String>>::new();
            for (file, names) in &self.by_file {
                for key in names {
                    let files = map.entry(key.clone()).or_default();
                    if files.last() != Some(file) {
                        files.push(file.clone());
                    }
                }
            }
            map
        });
        providers.get(name).map_or(&[], Vec::as_slice)
    }
}
