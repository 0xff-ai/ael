//! Global and adapter-contributed production ignore and test conventions.

use std::path::Path;

use itertools::Itertools;

use crate::core::Registry;
use crate::{EnabledLanguages, IgnoreFilter, LanguageId};

const TESTS_DIR: &str = "**/tests/**";
const TEST_DIR: &str = "**/test/**";
const TEST_SUFFIX: &str = "**/*_test.*";
const TEST_PREFIX: &str = "**/test_*.*";
const DOT_TEST: &str = "**/*.test.*";
const DOT_SPEC: &str = "**/*.spec.*";

pub const GLOBAL_PRODUCTION_IGNORES: &[&str] = &[
    "tests/**",
    TESTS_DIR,
    "test/**",
    TEST_DIR,
    "benches/**",
    "**/benches/**",
    "bench/**",
    "**/bench/**",
    "examples/**",
    "**/examples/**",
    "docs/**",
    "**/docs/**",
    TEST_SUFFIX,
    TEST_PREFIX,
    DOT_TEST,
    DOT_SPEC,
];

pub const GLOBAL_AUTO_IGNORE_DIRS: &[&str] = &[
    "deps",
    "fixtures",
    "gen",
    "generated",
    "testdata",
    "third_party",
];

pub use crate::core::CoreLanguageConventions as LanguageConventions;
pub use crate::core::project_model::Conventions;

/// A rule belongs to the enabled adapter declaring it, even for cross-language configs.
pub fn auto_ignored_in(
    registry: &Registry,
    path: &str,
    enabled: impl Fn(LanguageId) -> bool,
) -> bool {
    let Some(host) = registry.language_for_path(Path::new(path)) else {
        return false;
    };
    auto_ignored_with(host, registry.languages(), path, enabled)
}

fn auto_ignored_with<'a>(
    host: &'static crate::LanguageMeta,
    all_languages: impl IntoIterator<Item = &'a crate::LanguageMeta>,
    path: &str,
    enabled: impl Fn(LanguageId) -> bool,
) -> bool {
    if !enabled(host.id) {
        return false;
    }
    let name = path.rsplit('/').next().unwrap();
    let Some((stem, _)) = name.rsplit_once('.') else {
        return false;
    };
    host.conventions
        .auto_ignore_file_suffixes
        .iter()
        .any(|suffix| name.ends_with(suffix))
        || all_languages.into_iter().any(|meta| {
            meta.conventions
                .auto_ignore_tool_configs
                .contains(&(host.id.as_str(), stem))
                && enabled(meta.id)
        })
}

#[derive(Debug, Clone)]
pub struct EffectiveConventions {
    languages: EnabledLanguages,
    test_filter: IgnoreFilter,
    manifest_test_filter: IgnoreFilter,
    manifest_ignore_filter: IgnoreFilter,
    auto_ignore_dirs: Vec<String>,
}

fn unique<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    values.into_iter().unique().map(str::to_owned).collect()
}

// Production globs intentionally span multiple dots. Inventory and test evidence
// require a test marker immediately before the final extension.
fn has_dot_test_stem(stem: &str) -> bool {
    stem.ends_with(".test") || stem.ends_with(".spec")
}

impl EffectiveConventions {
    pub fn for_registry(registry: &'static Registry) -> Self {
        Self::for_languages(&EnabledLanguages::from_registry(registry), [])
    }

    pub fn for_languages(
        languages: &EnabledLanguages,
        model_conventions: impl IntoIterator<Item = Conventions>,
    ) -> Self {
        let mut tests = vec![TESTS_DIR, TEST_DIR, TEST_PREFIX];
        for meta in languages.catalog.metadata.values() {
            tests.extend_from_slice(meta.conventions.test_globs);
        }
        let models: Vec<_> = model_conventions.into_iter().collect();
        let patterns = |select: fn(&Conventions) -> &Vec<String>| {
            models.iter().flat_map(select).map(String::as_str)
        };
        Self {
            languages: languages.clone(),
            test_filter: IgnoreFilter::new(unique(tests)),
            manifest_test_filter: IgnoreFilter::new(unique(patterns(|model| &model.test_globs))),
            manifest_ignore_filter: IgnoreFilter::new(unique(patterns(|model| {
                &model.ignored_globs
            }))),
            auto_ignore_dirs: unique(
                GLOBAL_AUTO_IGNORE_DIRS
                    .iter()
                    .copied()
                    .chain(patterns(|model| &model.auto_ignore_dirs)),
            ),
        }
    }

    pub fn production_ignore_patterns(&self, custom: &[String]) -> Vec<String> {
        unique(
            GLOBAL_PRODUCTION_IGNORES.iter().copied().chain(
                self.test_filter
                    .patterns()
                    .iter()
                    .chain(self.manifest_test_filter.patterns())
                    .chain(self.manifest_ignore_filter.patterns())
                    .chain(custom)
                    .map(String::as_str),
            ),
        )
    }

    pub fn effective_ignore_filter(&self, custom: &[String]) -> IgnoreFilter {
        IgnoreFilter::new(self.production_ignore_patterns(custom))
    }

    /// Benchmarks, examples and documentation are excluded from production but aren't tests.
    pub fn is_test_path(&self, path: &str) -> bool {
        let path = crate::normalize_repo_path(path);
        let name = path.rsplit('/').next().unwrap();
        name.rsplit_once('.')
            .is_some_and(|(stem, _)| stem.ends_with("_test") || has_dot_test_stem(stem))
            || self.test_filter.is_ignored(&path)
            || self.is_manifest_test(&path)
    }

    /// Co-change evidence includes test suites without a language adapter.
    pub fn is_test_partner(&self, path: &str) -> bool {
        let path = crate::normalize_repo_path(path);
        self.is_test_path(&path)
            || path.ends_with(".tcl")
            || path.ends_with(".bats")
            || path
                .rsplit('/')
                .skip(1)
                .any(|dir| matches!(dir, "__tests__" | "spec"))
    }

    /// Only model-supplied tests affect tiers beyond the caller's configured filter.
    pub fn is_manifest_test(&self, path: &str) -> bool {
        self.manifest_test_filter.is_ignored(path)
    }

    pub fn is_manifest_ignored(&self, path: &str) -> bool {
        self.manifest_ignore_filter.is_ignored(path)
    }

    fn language(&self, file: &str) -> LanguageConventions {
        self.languages
            .registry
            .language_for_path(Path::new(file))
            .filter(|meta| self.languages.contains(meta.id))
            .map_or(LanguageConventions::EMPTY, |meta| meta.conventions)
    }

    pub fn is_auto_ignored_file(&self, path: &str) -> bool {
        auto_ignored_in(self.languages.registry, path, |id| {
            self.languages.contains(id)
        })
    }

    pub fn is_auto_ignore_dir(&self, dir: &str) -> bool {
        GLOBAL_AUTO_IGNORE_DIRS.contains(&dir.rsplit('/').next().unwrap())
            || self.auto_ignore_dirs.iter().any(|path| path == dir)
    }

    pub fn auto_ignore_dirs(&self) -> &[String] {
        &self.auto_ignore_dirs
    }

    pub fn sibling_test_candidates(&self, file: &str) -> Vec<String> {
        let start = file.rfind('/').map_or(0, |i| i + 1);
        let (prefix, name) = file.split_at(start);
        let Some((stem, ext)) = name.rsplit_once('.') else {
            return vec![];
        };
        let suffixes = self.language(file).sibling_test_suffixes;
        unique(suffixes.iter().copied().chain([".test", ".spec", "_test"]))
            .into_iter()
            .map(|suffix| format!("{prefix}{stem}{suffix}.{ext}"))
            .chain([format!("{prefix}test_{name}")])
            .collect()
    }
}
