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
    LoadInput, ManifestIssue,
    ManifestPattern::{self, Exact, PrefixSuffix, RootExact},
    ManifestStatus,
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

pub fn split_npm_package(pkg_rest: &str) -> (&str, Option<&str>) {
    let scope = usize::from(pkg_rest.starts_with('@'));
    match pkg_rest.match_indices('/').nth(scope) {
        Some((i, _)) => (&pkg_rest[..i], Some(&pkg_rest[i + 1..])),
        None => (pkg_rest, None),
    }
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

    fn select_members(&mut self) -> Result<(), (RepoPath, String)> {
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
            let error = |message| (RepoPath::new(file), message);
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

pub fn manifest_parts(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

pub fn manifest_path(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.into()
    } else {
        format!("{dir}/{name}")
    }
}

pub fn rejected(statuses: &BTreeMap<RepoPath, ManifestStatus>, dir: &str, name: &str) -> bool {
    let path = manifest_path(dir, name);
    matches!(
        statuses.get(path.as_str()),
        Some(ManifestStatus::Rejected { .. })
    )
}

fn reject<T>(loaded: &mut ModelLoad<T>, path: RepoPath, reason: String) {
    loaded.issues.push(ManifestIssue {
        path: path.clone(),
        operation: "parse",
        message: reason.clone(),
    });
    loaded
        .statuses
        .insert(path, ManifestStatus::Rejected { reason });
}

pub fn load_manifests<T: Default>(
    input: &LoadInput,
    read: impl Fn(&mut T, &RepoPath, Result<&str, String>) -> Result<(), String>,
) -> ModelLoad<T> {
    let mut loaded = ModelLoad::default();
    for (path, bytes) in input.manifests {
        let result = RepoPath::parse(path)
            .map_err(|e| e.to_string())
            .and_then(|_| {
                let source =
                    std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
                        .map_err(|e| e.to_string());
                read(&mut loaded.data, path, source)
            });
        match result {
            Ok(()) => {
                loaded.statuses.insert(path.clone(), ManifestStatus::Parsed);
            }
            Err(e) => reject(&mut loaded, path.clone(), e),
        }
    }
    loaded
}

pub fn fingerprint<T: serde::Serialize>(loaded: &ModelLoad<T>) -> [u8; 32] {
    *blake3::hash(&serde_json::to_vec(&(&loaded.data, &loaded.statuses)).unwrap()).as_bytes()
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
        let mut loaded = load_manifests(input, |data: &mut NpmData, path, source| {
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
        if let Err((path, reason)) = loaded.data.select_members() {
            reject(&mut loaded, path, reason)
        }
        loaded
    }

    fn fingerprint(&self, loaded: &ModelLoad<NpmData>) -> [u8; 32] {
        fingerprint(loaded)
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
                    if !loaded.data.members.contains(dir)
                        || rejected(&loaded.statuses, dir, "package.json")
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
                    complete: !loaded.issues.iter().any(|i| {
                        ael_ast::model::valid_file_path(&i.path) && manifest_parts(&i.path).0 == dir
                    }),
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
            split_npm_package("react/jsx-runtime"),
            ("react", Some("jsx-runtime"))
        );
        assert_eq!(
            split_npm_package("@org/pkg/sub/a"),
            ("@org/pkg", Some("sub/a"))
        );
        assert_eq!(split_npm_package("@org/pkg"), ("@org/pkg", None));
    }
}
