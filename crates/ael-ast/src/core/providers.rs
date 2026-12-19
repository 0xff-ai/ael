//! Shared language-blind building blocks for [`Language`] pack implementations:
//! reversible name-provider tables, directory ancestor lookup, and prefix matchers.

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

/// Directories enclosing `file`, nearest first, ending with repository root `""`.
pub fn enclosing_dirs(file: &str) -> impl DoubleEndedIterator<Item = &str> {
    std::iter::once("")
        .chain(file.match_indices('/').map(|(i, _)| &file[..i]))
        .rev()
}

/// Nearest entry in `by_dir` at or above `file`, returning `(dir, &value)`.
pub fn nearest_in_dir<'a, T>(
    by_dir: &'a BTreeMap<String, T>,
    file: &str,
) -> Option<(&'a str, &'a T)> {
    enclosing_dirs(file)
        .find_map(|dir| by_dir.get_key_value(dir))
        .map(|(dir, value)| (dir.as_str(), value))
}

/// Segment-boundary slash prefix match (`"pkg/sub"` matches `"pkg"` and `"pkg/"`, not `"pkg2"`).
pub fn slash_prefix_matches(specifier: &str, declared: &str) -> bool {
    specifier
        .strip_prefix(declared.trim_end_matches('/'))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Segment-boundary dot prefix match (`"com.acme.Foo"` matches `"com.acme"`, not `"com.acmex"`).
pub fn dot_prefix_matches(specifier: &str, declared: &str) -> bool {
    specifier
        .strip_prefix(declared)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}
