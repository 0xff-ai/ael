use std::collections::BTreeSet;
use std::path::Path;

use crate::{EngineError, EngineResult};
use ael_ast::{
    EnabledLanguages, IgnoreFilter, IndexConfig, LanguageMaturity, SourceRootError,
    validate_source_roots,
};
use ael_model::{
    Diagnostic, FeatureGate, FeatureKind, FeatureSpec, ImportPrecisionKind,
    LanguageCapabilitySummary, Maturity, PackId, Rule, Severity, TestEntryDetectionKind,
    VariantArray, Workspace,
};

/// Resolve the workspace's language gates against the compiled adapters.
///
/// # Errors
/// Returns invalid input for unknown languages or conflicting extensions.
pub fn validate_experimental_languages(ws: &Workspace) -> EngineResult<EnabledLanguages> {
    let ids = ws
        .settings
        .experimental
        .iter()
        .map(|FeatureGate::Lang(id)| id.clone())
        .collect();
    ael_langs::builtins()
        .bind_languages(&ids)
        .map_err(|err| EngineError::InvalidInput(err.to_string()))
}

fn asset_glob(pattern: &str) -> EngineResult<globset::Glob> {
    globset::GlobBuilder::new(&ael_ast::normalize_repo_path(pattern))
        .literal_separator(true)
        .build()
        .map_err(|e| {
            EngineError::InvalidInput(format!("invalid track_assets pattern {pattern:?}: {e}"))
        })
}

/// Validated glob matcher for `[ael] track_assets` entries.
pub(crate) struct AssetMatcher(globset::GlobSet);

impl AssetMatcher {
    pub(crate) fn compile(patterns: &[String]) -> EngineResult<Self> {
        let mut builder = globset::GlobSetBuilder::new();
        for pattern in patterns {
            builder.add(asset_glob(pattern)?);
        }
        builder
            .build()
            .map(Self)
            .map_err(|e| EngineError::InvalidInput(format!("invalid track_assets: {e}")))
    }

    pub(crate) fn is_match(&self, file: &str) -> bool {
        self.0.is_match(file)
    }
}

pub(crate) fn asset_matcher(patterns: &[String]) -> EngineResult<AssetMatcher> {
    AssetMatcher::compile(patterns)
}

fn index_config(
    ws: &Workspace,
    exclude: IgnoreFilter,
    languages: EnabledLanguages,
) -> (IndexConfig, Vec<SourceRootError>) {
    let validation = validate_source_roots(&ws.settings.source_roots, &languages);
    let config = ael_langs::builtins()
        .config_from_exclude_filter(exclude)
        .with_languages(languages)
        .with_validated_source_roots(validation.valid)
        .with_track_assets(ws.settings.track_assets.clone());
    (config, validation.errors)
}

/// Head settings must be valid before indexing or comparing any sources.
pub(crate) fn build_head_index_config(ws: &Workspace) -> EngineResult<IndexConfig> {
    let languages = validate_experimental_languages(ws)?;
    asset_matcher(&ws.settings.track_assets)?;
    let exclude = IgnoreFilter::new(ws.settings.ignore.clone());
    let (config, errors) = index_config(ws, exclude, languages);
    if !errors.is_empty() {
        return Err(EngineError::InvalidInput(
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        ));
    }
    Ok(config)
}

/// Keep historical coverage where possible, diagnosing each unavailable adapter.
pub(crate) fn build_base_index_config(
    ws: &Workspace,
    effective_exclude: IgnoreFilter,
) -> (IndexConfig, Vec<Diagnostic>) {
    let mut accepted = BTreeSet::new();
    let mut languages = ael_langs::builtins().default_languages();
    let mut diagnostics = Vec::new();
    for gate in &ws.settings.experimental {
        let FeatureGate::Lang(id) = gate;
        accepted.insert(id.clone());
        match ael_langs::builtins().bind_languages(&accepted) {
            Ok(bound) => languages = bound,
            Err(err) => {
                accepted.remove(id);
                diagnostics.push(Diagnostic::with_severity(
                    Severity::Warning,
                    Rule::SpecSchema,
                    format!("Dropped base experimental gate `{gate}` from kcl.mod [ael]: {err}"),
                ));
            }
        }
    }
    let (mut config, errors) = index_config(ws, effective_exclude, languages);
    config
        .track_assets
        .retain(|pattern| match asset_glob(pattern) {
            Ok(_) => true,
            Err(err) => {
                diagnostics.push(Diagnostic::with_severity(
                    Severity::Warning,
                    Rule::SpecSchema,
                    format!("Dropped base kcl.mod [ael] entry: {err}"),
                ));
                false
            }
        });
    diagnostics.extend(errors.into_iter().map(|error| {
        Diagnostic::with_severity(
            Severity::Warning,
            Rule::SpecSchema,
            format!("Dropped base kcl.mod [ael.source_roots] entry: {error}"),
        )
    }));
    (config, diagnostics)
}

pub(crate) fn manifest_settings(dir: &Path) -> EngineResult<Workspace> {
    let invalid = |e: anyhow::Error| EngineError::InvalidInput(format!("{e:#}"));
    let mut manifest = ael_kcl::KclManifest::load(dir).map_err(invalid)?;
    Ok(Workspace {
        packs: manifest.enabled_packs().map_err(invalid)?,
        settings: manifest.take_index_settings().map_err(invalid)?,
        ..Workspace::default()
    })
}

/// Report effective features, using defaults for absent or empty workspaces.
///
/// # Errors
/// Returns workspace loading failures and invalid manifest gates.
pub fn workspace_features(root: &Path) -> EngineResult<Vec<FeatureSpec>> {
    let ws = manifest_settings(&root.join(".ael"))?;
    Ok(list_features(
        &validate_experimental_languages(&ws)?,
        &ws.packs,
    ))
}

/// Static capability summary and known blind spots for one language adapter.
#[must_use]
pub fn language_capabilities(
    lang_id: &str,
    caps: ael_ast::LanguageCapabilities,
) -> LanguageCapabilitySummary {
    let (import_precision, reexport_forwarding, test_entry_detection, known_limits): (
        ImportPrecisionKind,
        bool,
        TestEntryDetectionKind,
        &[&str],
    ) = match lang_id {
        "rust" => (
            ImportPrecisionKind::SymbolReexport,
            true,
            TestEntryDetectionKind::Attribute,
            &[
                "trait dispatch",
                "macros and macro-generated tests",
                "cfg-gated modules",
            ],
        ),
        "typescript" => (
            ImportPrecisionKind::SymbolReexport,
            true,
            TestEntryDetectionKind::BlockOrNaming,
            &[
                "dynamic imports and require()",
                "callbacks and framework/middleware dispatch",
                "mixed type-only barrel nuances",
            ],
        ),
        "python" => (
            ImportPrecisionKind::SymbolReexport,
            true,
            TestEntryDetectionKind::BlockOrNaming,
            &[
                "dynamic attribute access and monkey-patching",
                "wildcard or runtime imports",
            ],
        ),
        "go" => (
            ImportPrecisionKind::Symbol,
            false,
            TestEntryDetectionKind::BlockOrNaming,
            &[
                "same-package references (no import statement)",
                "interface dispatch",
            ],
        ),
        "java" => (
            ImportPrecisionKind::Symbol,
            false,
            TestEntryDetectionKind::Attribute,
            &[
                "same-package references (no import statement)",
                "interface/virtual dispatch and reflection",
            ],
        ),
        "c" => (
            ImportPrecisionKind::TransitiveInclude,
            false,
            TestEntryDetectionKind::PathOrNaming,
            &[
                "flat header/link namespace (no symbol-level imports)",
                "preprocessor macros and conditional #ifdef",
                "heuristic test-path entries",
            ],
        ),
        "csharp" => (
            ImportPrecisionKind::File,
            false,
            TestEntryDetectionKind::Attribute,
            &[
                "namespace-wide `using` directives (file-level)",
                "same-namespace references and interface dispatch",
            ],
        ),
        "solidity" => (
            ImportPrecisionKind::File,
            false,
            TestEntryDetectionKind::PathOrNaming,
            &[
                "file-level import routing",
                "overloaded functions share one qualified symbol",
            ],
        ),
        "gdscript" => (
            ImportPrecisionKind::File,
            false,
            TestEntryDetectionKind::PathOrNaming,
            &[
                "dynamic load()/preload() paths",
                "signal and scene-tree dispatch",
            ],
        ),
        "luau" => (
            ImportPrecisionKind::File,
            false,
            TestEntryDetectionKind::PathOrNaming,
            &[
                "dynamic require() expressions",
                "metatable/dynamic dispatch",
            ],
        ),
        "cuda" => (
            ImportPrecisionKind::None,
            false,
            TestEntryDetectionKind::PathOrNaming,
            &[
                "#include resolution unsupported",
                "preprocessor macros",
                "heuristic test-path entries",
            ],
        ),
        _ => {
            let precision = if caps.has_transitive_includes {
                ImportPrecisionKind::TransitiveInclude
            } else if caps.symbol_level_imports {
                ImportPrecisionKind::Symbol
            } else {
                ImportPrecisionKind::File
            };
            (
                precision,
                false,
                TestEntryDetectionKind::PathOrNaming,
                &["dynamic dispatch and metaprogramming"],
            )
        }
    };

    LanguageCapabilitySummary {
        import_precision,
        reexport_forwarding,
        flat_namespace: caps.flat_namespace,
        test_entry_detection,
        known_limits: known_limits.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// List all compiled features by kind and canonical identifier.
#[must_use]
pub fn list_features(
    enabled: &EnabledLanguages,
    enabled_packs: &BTreeSet<PackId>,
) -> Vec<FeatureSpec> {
    let languages = ael_langs::builtins().languages().map(|meta| {
        let lang = meta.id;
        let default_enabled = meta.is_default_enabled();
        FeatureSpec {
            id: format!("lang:{lang}"),
            kind: FeatureKind::Language,
            display_name: meta.display_name.into(),
            maturity: match meta.maturity {
                LanguageMaturity::Experimental => Maturity::Experimental,
                LanguageMaturity::Preview => Maturity::Preview,
                LanguageMaturity::Stable => Maturity::Stable,
                LanguageMaturity::Deprecated => Maturity::Deprecated,
            },
            default_enabled,
            enabled: enabled.contains(lang),
            capabilities: Some(language_capabilities(lang.as_str(), meta.capabilities)),
        }
    });
    let packs = PackId::VARIANTS.iter().map(|pack| FeatureSpec {
        id: format!("pack:{pack}"),
        kind: FeatureKind::Pack,
        display_name: match pack {
            PackId::Security => "Security",
        }
        .into(),
        maturity: Maturity::Stable,
        default_enabled: false,
        enabled: enabled_packs.contains(pack),
        capabilities: None,
    });
    let mut features: Vec<_> = languages.chain(packs).collect();
    features.sort_by(|a, b| (a.kind, &a.id).cmp(&(b.kind, &b.id)));
    features
}
