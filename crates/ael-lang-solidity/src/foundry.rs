use std::collections::{BTreeMap, BTreeSet};

use ael_ast::RepoPath;
use ael_ast::core::{CoreBuildUnit, ModelLoad, ProjectModel, ProjectModelId, UnitInclusion};
use ael_ast::project_model::{
    Conventions, LoadInput,
    ManifestPattern::{self, Exact},
};
use ael_project_npm::{fingerprint, load_manifests, manifest_parts, rejected};

use super::join;

pub const FOUNDRY_MODEL_ID: ProjectModelId = ProjectModelId::new("foundry");
pub(crate) struct FoundryModel;
#[derive(Default, Debug, PartialEq, Eq, serde::Serialize)]
pub struct FoundryData {
    pub(crate) projects: BTreeMap<String, FoundryManifest>,
    pub(crate) remappings: BTreeMap<String, Vec<SolidityRemapping>>,
}

impl ProjectModel for FoundryModel {
    type Loaded = FoundryData;
    fn id(&self) -> ProjectModelId {
        FOUNDRY_MODEL_ID
    }

    fn manifests(&self) -> &'static [ManifestPattern] {
        &[Exact("foundry.toml"), Exact("remappings.txt")]
    }

    fn load(&self, input: &LoadInput) -> ModelLoad<FoundryData> {
        load_manifests(input, |data: &mut FoundryData, path, source| {
            let (dir, name) = manifest_parts(path);
            match name {
                "foundry.toml" => {
                    let project = data.projects.entry(dir.into()).or_default();
                    *project = FoundryManifest::parse(source?)?;
                }
                "remappings.txt" => {
                    let rules = data.remappings.entry(dir.into()).or_default();
                    *rules = parse_remappings_txt(source?)?;
                }
                _ => unreachable!(),
            }
            Ok(())
        })
    }

    fn fingerprint(&self, loaded: &ModelLoad<FoundryData>) -> [u8; 32] {
        fingerprint(loaded)
    }

    fn build_units(&self, loaded: &ModelLoad<FoundryData>) -> Vec<CoreBuildUnit> {
        let roots: BTreeSet<_> = loaded
            .statuses
            .keys()
            .filter(|path| ael_ast::model::valid_file_path(path))
            .map(|path| manifest_parts(path).0)
            .collect();
        roots
            .into_iter()
            .map(|dir| CoreBuildUnit {
                root: RepoPath::new(dir),
                kind: self.build_unit_kind(),
                inclusion: if dir.is_empty() {
                    UnitInclusion::Always
                } else {
                    UnitInclusion::NeedsProductionSources
                },
                name: None,
                exports: Vec::new(),
                complete: !rejected(&loaded.statuses, dir, "foundry.toml")
                    && !rejected(&loaded.statuses, dir, "remappings.txt"),
            })
            .collect()
    }

    fn conventions(&self, loaded: &ModelLoad<FoundryData>) -> Conventions {
        // Parents sort before their descendants. Vendored manifests still
        // supply source paths for routing, but cannot propose ignore rules.
        let mut dirs = BTreeSet::<String>::new();
        for (root, project) in &loaded.data.projects {
            if rejected(&loaded.statuses, root, "foundry.toml")
                || dirs.contains(root)
                || root
                    .match_indices('/')
                    .any(|(i, _)| dirs.contains(&root[..i]))
            {
                continue;
            }
            for lib in project
                .libs
                .iter()
                .map(String::as_str)
                .chain(["dependencies"])
            {
                if !lib.split('/').any(|part| part == "..")
                    && let Some(dir) = join(root, lib)
                    && dir != *root
                {
                    dirs.insert(dir);
                }
            }
        }
        Conventions {
            auto_ignore_dirs: dirs.into_iter().collect(),
            ..Default::default()
        }
    }
}

/// Single Solidity import remapping rule (`[context:]prefix=target`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct SolidityRemapping {
    pub(super) context: Option<String>,
    pub(super) prefix: String,
    pub(super) target: String,
}

/// Parsed Foundry project configuration from `foundry.toml` (`[profile.default]`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct FoundryManifest {
    pub(super) src: String,
    pub(crate) libs: Vec<String>,
    pub(super) include_paths: Vec<String>,
    pub(super) remappings: Vec<SolidityRemapping>,
    pub(super) auto_detect_remappings: bool,
}

impl Default for FoundryManifest {
    fn default() -> Self {
        Self {
            src: "src".to_owned(),
            libs: vec!["lib".to_owned()],
            include_paths: Vec::new(),
            remappings: Vec::new(),
            auto_detect_remappings: true,
        }
    }
}

impl FoundryManifest {
    pub(crate) fn parse(source: &str) -> Result<Self, String> {
        let mut manifest = Self::default();
        let input: FoundryFile = toml::from_str(source).map_err(|e| e.to_string())?;
        let p = input.profile.default;
        if let Some(src) = p.src.as_deref().and_then(normalize_manifest_dir) {
            manifest.src = src;
        }
        let dirs = |items: Vec<String>| {
            items
                .iter()
                .filter_map(|s| normalize_manifest_dir(s))
                .collect()
        };
        if let Some(libs) = p.libs {
            manifest.libs = dirs(libs);
        }
        manifest.include_paths = dirs(p.include_paths);
        manifest.remappings = p
            .remappings
            .iter()
            .map(|s| remapping(s))
            .collect::<Result<_, _>>()?;
        if let Some(auto) = p.auto_detect_remappings {
            manifest.auto_detect_remappings = auto;
        }
        Ok(manifest)
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct FoundryFile {
    profile: Profiles,
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct Profiles {
    default: FoundryProfile,
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct FoundryProfile {
    src: Option<String>,
    libs: Option<Vec<String>>,
    include_paths: Vec<String>,
    remappings: Vec<String>,
    auto_detect_remappings: Option<bool>,
}

fn remapping(line: &str) -> Result<SolidityRemapping, String> {
    parse_remapping_entry(line).ok_or_else(|| format!("invalid remapping {line:?}"))
}

pub(crate) fn parse_remappings_txt(source: &str) -> Result<Vec<SolidityRemapping>, String> {
    source
        .lines()
        .map(|s| s.split_once('#').map_or(s, |(line, _)| line))
        .map(|s| s.split_once(" //").map_or(s, |(line, _)| line).trim())
        .filter(|s| !s.is_empty() && !s.starts_with("//"))
        .map(remapping)
        .collect()
}

fn parse_remapping_entry(line: &str) -> Option<SolidityRemapping> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
        return None;
    }
    let (lhs, rhs) = trimmed.split_once('=')?;
    let clean = |s: &str| s.trim().replace('\\', "/");
    let (context, prefix) = lhs.split_once(':').unwrap_or(("", lhs));
    let context = clean(context);
    let context = (!context.is_empty()).then_some(context);
    let prefix = clean(prefix);
    let mut target = clean(rhs);
    if prefix.is_empty() || target.is_empty() {
        return None;
    }
    if prefix.ends_with('/') && !target.ends_with('/') {
        target.push('/');
    }
    Some(SolidityRemapping {
        context,
        prefix,
        target,
    })
}

fn normalize_manifest_dir(raw: &str) -> Option<String> {
    let normalized = raw.trim().replace('\\', "/");
    let trimmed = normalized.trim_start_matches("./").trim_end_matches('/');
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}
