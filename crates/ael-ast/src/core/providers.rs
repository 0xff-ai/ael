//! Lazy name-provider lookup tables for [`Language`](crate::core::Language) pack implementations.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::core::{Language, ResolveCx};

/// Lazy deterministic `key -> files` inversion built on demand from a pack's indexed slot files.
#[derive(Debug)]
pub struct ImportProviders<K: Ord> {
    by_name: OnceLock<BTreeMap<K, Vec<String>>>,
}

impl<K: Ord> Default for ImportProviders<K> {
    fn default() -> Self {
        Self {
            by_name: OnceLock::new(),
        }
    }
}

impl<K: Ord + Clone> Clone for ImportProviders<K> {
    fn clone(&self) -> Self {
        Self {
            by_name: self.by_name.clone(),
        }
    }
}

impl<K: Ord + Clone> ImportProviders<K> {
    pub fn resolve<'a, L>(&'a self, cx: &ResolveCx<'_, L>, name: &K) -> &'a [String]
    where
        L: Language<FileData = Vec<K>>,
    {
        let providers = self.by_name.get_or_init(|| {
            let mut map = BTreeMap::<K, Vec<String>>::new();
            for (file, _, names) in cx.slot_files() {
                for key in names {
                    let files = map.entry(key.clone()).or_default();
                    if files.last().map(String::as_str) != Some(file) {
                        files.push(file.to_owned());
                    }
                }
            }
            map
        });
        providers.get(name).map_or(&[], Vec::as_slice)
    }
}
