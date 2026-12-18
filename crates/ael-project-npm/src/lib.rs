//! npm package metadata and workspace discovery shared by Node and Solidity.

use std::collections::{BTreeMap, BTreeSet};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use serde_json::Value;

use ael_ast::RepoPath;
use ael_ast::core::{
    CoreBuildUnit, ModelLoad, NameCandidate, ProjectModel, ProjectModelId, RegistryBuilder,
    UnitInclusion,
};
use ael_ast::project_model::{
    LoadInput,
    ManifestPattern::{self, Exact, PrefixSuffix, RootExact},
    manifest_parts,
};

pub const VALUE_FIELDS: &[&str] = &["source", "module", "main", "types"];
pub const TYPE_FIELDS: &[&str] = &["types", "typings", "source", "module", "main"];

pub const NPM_MODEL_ID: ProjectModelId = ProjectModelId::new("npm");
pub fn register(b: &mut RegistryBuilder) {
    b.shared_model(NpmModel);
}

pub struct NpmModel;
/// Parsed metadata and raw JSON from an indexed `package.json` manifest.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TsPackageManifest {
    // OXC consumes the original manifest. Only the routing fields participate in fingerprints.
    #[serde(skip)]
    pub raw_json: String,
    routing: BTreeMap<String, Value>,
    pub is_esm: bool,
    name: Option<String>,
    workspaces: Vec<String>,
}

impl TsPackageManifest {
    fn export_keys(&self) -> Vec<String> {
        match self.routing.get("exports") {
            Some(Value::String(target)) => vec![target.clone()],
            Some(Value::Object(map)) => {
                let mut keys: Vec<_> = map.keys().cloned().collect();
                keys.sort();
                keys
            }
            _ => Vec::new(),
        }
    }

    fn from_package(source: &str, map: &serde_json::Map<String, Value>) -> Self {
        let nonempty = |v: &Value| {
            v.as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let workspaces = map
            .get("workspaces")
            .and_then(|v| v.get("packages").unwrap_or(v).as_array())
            .into_iter()
            .flatten()
            .filter_map(nonempty)
            .collect();
        let routing = TYPE_FIELDS
            .iter()
            .copied()
            .chain(VALUE_FIELDS.iter().copied())
            .chain(["exports", "imports"])
            .filter_map(|field| Some((field.to_owned(), map.get(field)?.clone())))
            .collect();
        Self {
            routing,
            raw_json: source.to_owned(),
            is_esm: map.get("type").and_then(Value::as_str) == Some("module"),
            name: map.get("name").and_then(nonempty),
            workspaces,
        }
    }
}

#[derive(serde::Deserialize)]
struct PnpmWorkspace {
    #[serde(default)]
    packages: Vec<String>,
}

fn parse_pnpm_workspace_packages(yaml: &str) -> Result<Vec<String>, String> {
    serde_saphyr::from_str::<PnpmWorkspace>(yaml)
        .map(|w| w.packages)
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpmPackageRef<'a> {
    pub name: &'a str,
    pub subpath: Option<&'a str>,
}

impl<'a> NpmPackageRef<'a> {
    pub fn parse(pkg_rest: &'a str) -> Self {
        let scope = usize::from(pkg_rest.starts_with('@'));
        match pkg_rest.match_indices('/').nth(scope) {
            Some((i, _)) => Self {
                name: &pkg_rest[..i],
                subpath: Some(&pkg_rest[i + 1..]),
            },
            None => Self {
                name: pkg_rest,
                subpath: None,
            },
        }
    }
}

struct MemberSelectionError {
    path: RepoPath,
    reason: String,
}

#[derive(Default, Debug, PartialEq, Eq, serde::Serialize)]
pub struct NpmData {
    pub ts_package_manifests: BTreeMap<String, TsPackageManifest>,
    pub ts_configs: BTreeMap<String, String>,
    #[serde(skip)]
    members: BTreeSet<String>,
    #[serde(skip)]
    pub packages: BTreeMap<String, Vec<String>>,
    pub pnpm_workspace_globs: Option<Vec<String>>,
}

fn workspace_globs<'a>(patterns: impl IntoIterator<Item = &'a str>) -> Result<GlobSet, String> {
    let mut builder = GlobSetBuilder::new();
    for raw in patterns {
        let pattern = raw.trim().trim_start_matches("./").trim_end_matches('/');
        builder.add(
            GlobBuilder::new(pattern)
                .literal_separator(true)
                .build()
                .map_err(|e| e.to_string())?,
        );
    }
    builder.build().map_err(|e| e.to_string())
}

impl NpmData {
    /// Include rejected members, whose package names may be unavailable.
    pub fn workspace_dirs(&self) -> impl Iterator<Item = &str> {
        self.members.iter().map(String::as_str)
    }

    fn select_members(&mut self) -> Result<(), MemberSelectionError> {
        let mut positive = Vec::new();
        let mut negative = Vec::new();
        for (file, patterns) in [
            ("pnpm-workspace.yaml", self.pnpm_workspace_globs.as_ref()),
            (
                "package.json",
                self.ts_package_manifests.get("").map(|p| &p.workspaces),
            ),
        ] {
            let Some(patterns) = patterns else { continue };
            let patterns = patterns.iter().map(|s| s.trim());
            let error = |reason| MemberSelectionError {
                path: RepoPath::new(file),
                reason,
            };
            positive.push(
                workspace_globs(patterns.clone().filter(|s| !s.starts_with('!'))).map_err(error)?,
            );
            negative.push(
                workspace_globs(patterns.filter_map(|s| s.strip_prefix('!'))).map_err(error)?,
            );
        }
        for (dir, pkg) in &self.ts_package_manifests {
            if !dir.is_empty()
                && positive.iter().any(|g| g.is_match(dir))
                && !negative.iter().any(|g| g.is_match(dir))
            {
                self.members.insert(dir.clone());
                if let Some(name) = &pkg.name {
                    self.packages
                        .entry(name.clone())
                        .or_default()
                        .push(dir.clone());
                }
            }
        }
        Ok(())
    }
}

impl ProjectModel for NpmModel {
    type Loaded = NpmData;
    fn id(&self) -> ProjectModelId {
        NPM_MODEL_ID
    }

    fn manifests(&self) -> &'static [ManifestPattern] {
        &[
            Exact("package.json"),
            RootExact("pnpm-workspace.yaml"),
            Exact("jsconfig.json"),
            PrefixSuffix {
                prefix: "tsconfig",
                suffix: ".json",
            },
        ]
    }

    fn referenced_manifests(&self, file: &RepoPath, bytes: &[u8]) -> Vec<RepoPath> {
        if !file.ends_with(".json") || manifest_parts(file).1 == "package.json" {
            return vec![];
        }
        let mut json = bytes
            .strip_prefix(b"\xef\xbb\xbf")
            .unwrap_or(bytes)
            .to_vec();
        if json_strip_comments::strip_slice(&mut json).is_err() {
            return vec![];
        }
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&json) else {
            return vec![];
        };
        let Some(extends) = value.get("extends") else {
            return vec![];
        };
        extends
            .as_array()
            .map_or(std::slice::from_ref(extends), Vec::as_slice)
            .iter()
            .filter_map(|v| v.as_str())
            .filter(|s| s.starts_with('.'))
            .filter_map(|s| ael_ast::normalize_rel_path(ael_ast::dir_of(file), s))
            .map(|s| {
                if s.ends_with(".json") {
                    s
                } else {
                    format!("{s}.json")
                }
            })
            .filter(|p| manifest_parts(p).1 != "package.json")
            .filter_map(|p| RepoPath::parse(&p).ok())
            .collect()
    }

    fn load(&self, input: &LoadInput) -> ModelLoad<NpmData> {
        let mut loaded = ModelLoad::load(input, |data: &mut NpmData, path, source| {
            let (dir, name) = manifest_parts(path);
            match name {
                "package.json" => {
                    // Even unreadable bytes delimit the enclosing package.
                    let manifest = data.ts_package_manifests.entry(dir.into()).or_default();
                    let source = source?;
                    let package = serde_json::from_str(source).map_err(|e| {
                        manifest.raw_json = source.into();
                        e.to_string()
                    })?;
                    *manifest = TsPackageManifest::from_package(source, &package);
                    for kind in [
                        "dependencies",
                        "devDependencies",
                        "peerDependencies",
                        "optionalDependencies",
                    ] {
                        if let Some(table) = package.get(kind) {
                            table
                                .as_object()
                                .ok_or_else(|| format!("expected {kind} object"))?;
                        }
                    }
                }
                "pnpm-workspace.yaml" => {
                    data.pnpm_workspace_globs = Some(parse_pnpm_workspace_packages(source?)?)
                }
                _ => {
                    data.ts_configs.insert(path.to_string(), source?.into());
                }
            }
            Ok(())
        });
        if let Err(err) = loaded.data.select_members() {
            loaded.reject(err.path, err.reason);
        }
        loaded
    }

    fn fingerprint(&self, loaded: &ModelLoad<NpmData>) -> [u8; 32] {
        loaded.fingerprint()
    }

    fn project_name(&self, loaded: &ModelLoad<NpmData>) -> Option<NameCandidate> {
        let name = loaded.data.ts_package_manifests.get("")?.name.as_deref()?;
        let name = name
            .strip_prefix('@')
            .and_then(|s| s.split_once('/'))
            .map_or(name, |(_, n)| n.trim());
        (!name.is_empty()).then(|| NameCandidate {
            priority: 20,
            name: name.into(),
        })
    }

    fn build_units(&self, loaded: &ModelLoad<NpmData>) -> Vec<CoreBuildUnit> {
        loaded
            .data
            .ts_package_manifests
            .iter()
            .filter_map(|(dir, pkg)| {
                let mut name = pkg.name.clone();
                if !dir.is_empty() {
                    if !loaded.data.members.contains(dir) || loaded.is_rejected(dir, "package.json")
                    {
                        return None;
                    }
                    name.get_or_insert_with(|| dir.rsplit('/').next().unwrap().into());
                }
                Some(CoreBuildUnit {
                    root: RepoPath::new(dir),
                    kind: self.build_unit_kind(),
                    name,
                    exports: pkg.export_keys(),
                    complete: !loaded
                        .issues
                        .iter()
                        .any(|i| RepoPath::is_valid(&i.path) && manifest_parts(&i.path).0 == dir),
                    inclusion: UnitInclusion::Always,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_scoped_and_unscoped_npm_specifiers() {
        assert_eq!(
            NpmPackageRef::parse("react/jsx-runtime"),
            NpmPackageRef {
                name: "react",
                subpath: Some("jsx-runtime"),
            }
        );
        assert_eq!(
            NpmPackageRef::parse("@org/pkg/sub/a"),
            NpmPackageRef {
                name: "@org/pkg",
                subpath: Some("sub/a"),
            }
        );
        assert_eq!(
            NpmPackageRef::parse("@org/pkg"),
            NpmPackageRef {
                name: "@org/pkg",
                subpath: None,
            }
        );
    }
}
