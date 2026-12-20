use std::collections::BTreeSet;
use std::path::Path;

use crate::{EngineError, EngineResult};
use ael_ast::{
    EnabledLanguages, IgnoreFilter, IndexConfig, LanguageMaturity, SourceRootError,
    validate_source_roots,
};
use ael_model::{
    Diagnostic, FeatureGate, FeatureKind, FeatureSpec, Maturity, PackId, Rule, Severity,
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

/// Combined non-production filter (`ignore` conventions plus `[ael] ignore` exclusions).
pub(crate) fn path_ignore(config: &IndexConfig) -> IgnoreFilter {
    if config.exclude.patterns().is_empty() {
        return config.ignore.clone();
    }
    IgnoreFilter::new(
        config
            .ignore
            .patterns()
            .iter()
            .chain(config.exclude.patterns())
            .cloned(),
    )
}

fn index_config(
    ws: &Workspace,
    ignore: IgnoreFilter,
    exclude: IgnoreFilter,
    languages: EnabledLanguages,
) -> (IndexConfig, Vec<SourceRootError>) {
    let validation = validate_source_roots(&ws.settings.source_roots, &languages);
    let config = ael_langs::builtins()
        .config_from_ignore_filter(ignore)
        .with_exclude(exclude)
        .with_languages(languages)
        .with_validated_source_roots(validation.valid)
        .with_track_assets(ws.settings.track_assets.clone());
    (config, validation.errors)
}

/// Head settings must be valid before indexing or comparing any sources.
pub(crate) fn build_head_index_config(ws: &Workspace) -> EngineResult<IndexConfig> {
    let languages = validate_experimental_languages(ws)?;
    asset_matcher(&ws.settings.track_assets)?;
    let ignore =
        ael_ast::EffectiveConventions::for_languages(&languages, []).effective_ignore_filter(&[]);
    let exclude = IgnoreFilter::new(ws.settings.ignore.clone());
    let (config, errors) = index_config(ws, ignore, exclude, languages);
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
    effective_ignore: IgnoreFilter,
    exclude: IgnoreFilter,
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
    let (mut config, errors) = index_config(ws, effective_ignore, exclude, languages);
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
    });
    let mut features: Vec<_> = languages.chain(packs).collect();
    features.sort_by(|a, b| (a.kind, &a.id).cmp(&(b.kind, &b.id)));
    features
}
