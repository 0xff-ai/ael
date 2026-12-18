//! Top-down build manifest (`Cargo.toml`, `package.json`, `go.mod`, `pyproject.toml`, `mix.exs`) and
//! `CODEOWNERS` discovery for `ael scan`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use ael_ast::{SymbolIndex, normalize_repo_path};
use serde::{Deserialize, Serialize};

/// Ecosystem / manifest kind for a discovered [`BuildUnit`].
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    strum::Display,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum BuildUnitKind {
    Cargo,
    Npm,
    Go,
    Python,
    Mix,
}

/// A build/package unit discovered from repository manifests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BuildUnit {
    pub name: String,
    pub kind: BuildUnitKind,
    pub root: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exports: Vec<String>,
}

/// One parsed rule from `CODEOWNERS`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CodeOwnerRule {
    pub pattern: String,
    pub owners: Vec<String>,
}

/// Top-down repository structure extracted from build manifests and `CODEOWNERS`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ManifestFacts {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub units: Vec<BuildUnit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codeowners_file: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub codeowners: Vec<CodeOwnerRule>,
}

impl ManifestFacts {
    /// Discover build units and `CODEOWNERS` rules under `repo_root`.
    #[must_use]
    pub fn discover(repo_root: &Path) -> Self {
        let mut discovery = UnitDiscovery::new(repo_root, Vec::new());
        discovery.discover_cargo();
        discovery.discover_package_json();
        discovery.discover_go_mod();
        discovery.discover_pyproject();
        discovery.discover_mix();
        let units = discovery.finish();
        let (codeowners_file, codeowners) = discover_codeowners(repo_root);
        Self {
            units,
            codeowners_file,
            codeowners,
        }
    }

    /// Add the Go modules, Python projects, and Mix apps below the root that hold indexed source
    /// files.
    ///
    /// The index finds every `go.mod`, `pyproject.toml`, and `mix.exs` that encloses a source file, so a
    /// repository with several modules or projects gets one unit for each. A manifest under an
    /// ignored directory, such as a module under `examples/`, encloses no indexed file and adds
    /// no unit.
    pub fn add_nested_units(&mut self, repo_root: &Path, index: &SymbolIndex) {
        let mut discovery = UnitDiscovery::new(repo_root, std::mem::take(&mut self.units));
        discovery.discover_nested(index);
        self.units = discovery.finish();
    }

    /// Return the longest matching build unit for a repo-relative file path, if any.
    #[must_use]
    pub fn unit_for_file<'a>(&'a self, file: &str) -> Option<&'a BuildUnit> {
        let norm = normalize_repo_path(file);
        self.units
            .iter()
            .filter(|unit| {
                unit.root == "."
                    || norm == unit.root
                    || norm
                        .strip_prefix(unit.root.as_str())
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .max_by_key(|unit| if unit.root == "." { 0 } else { unit.root.len() })
    }
}

struct UnitDiscovery<'a> {
    root: &'a Path,
    units: Vec<BuildUnit>,
    seen: BTreeSet<(BuildUnitKind, String)>,
}

impl<'a> UnitDiscovery<'a> {
    fn new(root: &'a Path, units: Vec<BuildUnit>) -> Self {
        let seen = units
            .iter()
            .map(|unit| (unit.kind, unit.root.clone()))
            .collect();
        Self { root, units, seen }
    }

    fn finish(mut self) -> Vec<BuildUnit> {
        self.units
            .sort_by(|a, b| a.root.cmp(&b.root).then_with(|| a.name.cmp(&b.name)));
        self.units
    }

    fn push(&mut self, name: String, kind: BuildUnitKind, root: String, exports: Vec<String>) {
        let norm_root = if root.is_empty() {
            ".".to_owned()
        } else {
            normalize_repo_path(&root).into_owned()
        };
        if self.seen.insert((kind, norm_root.clone())) {
            self.units.push(BuildUnit {
                name,
                kind,
                root: norm_root,
                exports,
            });
        }
    }

    fn discover_cargo(&mut self) {
        let manifest_path = self.root.join("Cargo.toml");
        let Ok(raw) = fs::read_to_string(&manifest_path) else {
            return;
        };
        let Ok(doc) = raw.parse::<toml::Table>() else {
            return;
        };
        if let Some(members) = doc
            .get("workspace")
            .and_then(|w| w.get("members"))
            .and_then(|m| m.as_array())
        {
            for member in members.iter().filter_map(toml::Value::as_str) {
                for rel_dir in expand_member_pattern(self.root, member) {
                    let member_toml = self.root.join(&rel_dir).join("Cargo.toml");
                    if let Ok(mraw) = fs::read_to_string(&member_toml)
                        && let Ok(mdoc) = mraw.parse::<toml::Table>()
                    {
                        let name = mdoc
                            .get("package")
                            .and_then(|p| p.get("name"))
                            .and_then(toml::Value::as_str)
                            .map(str::to_owned)
                            .unwrap_or_else(|| {
                                rel_dir.rsplit('/').next().unwrap_or(&rel_dir).to_owned()
                            });
                        self.push(name, BuildUnitKind::Cargo, rel_dir, Vec::new());
                    }
                }
            }
        }
        if let Some(name) = doc
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(toml::Value::as_str)
        {
            self.push(
                name.to_owned(),
                BuildUnitKind::Cargo,
                ".".to_owned(),
                Vec::new(),
            );
        }
    }

    fn discover_package_json(&mut self) {
        let pkg_path = self.root.join("package.json");
        let Ok(raw) = fs::read_to_string(&pkg_path) else {
            return;
        };
        let Ok(doc) = serde_json::from_str::<PackageJson>(&raw) else {
            return;
        };
        let root_name = doc.name.clone();
        let root_exports = doc.export_keys();
        for pattern in doc.workspace_patterns() {
            for rel_dir in expand_member_pattern(self.root, &pattern) {
                let member_pkg = self.root.join(&rel_dir).join("package.json");
                if let Ok(mraw) = fs::read_to_string(&member_pkg)
                    && let Ok(mdoc) = serde_json::from_str::<PackageJson>(&mraw)
                {
                    let exports = mdoc.export_keys();
                    let name = mdoc.name.unwrap_or_else(|| {
                        rel_dir.rsplit('/').next().unwrap_or(&rel_dir).to_owned()
                    });
                    self.push(name, BuildUnitKind::Npm, rel_dir, exports);
                }
            }
        }
        if let Some(name) = root_name {
            self.push(name, BuildUnitKind::Npm, ".".to_owned(), root_exports);
        }
    }

    fn discover_go_mod(&mut self) {
        let go_mod = self.root.join("go.mod");
        let Ok(raw) = fs::read_to_string(&go_mod) else {
            return;
        };
        for line in raw.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("module ") {
                let name = rest.trim().trim_matches('"').to_owned();
                if !name.is_empty() {
                    self.push(name, BuildUnitKind::Go, ".".to_owned(), Vec::new());
                }
                break;
            }
        }
    }

    fn discover_pyproject(&mut self) {
        let pyproject = self.root.join("pyproject.toml");
        let Ok(raw) = fs::read_to_string(&pyproject) else {
            return;
        };
        if let Some(name) = pyproject_name(&raw) {
            self.push(name, BuildUnitKind::Python, ".".to_owned(), Vec::new());
        }
    }

    fn discover_mix(&mut self) {
        let mix = self.root.join("mix.exs");
        let Ok(raw) = fs::read_to_string(&mix) else {
            return;
        };
        if let Some(name) = ael_ast::langs::elixir::mix_app_name(&raw) {
            self.push(name, BuildUnitKind::Mix, ".".to_owned(), Vec::new());
        }
    }

    fn discover_nested(&mut self, index: &SymbolIndex) {
        let holds_files = |root: &str| {
            index.parsed_files().any(|file| {
                file.strip_prefix(root)
                    .is_some_and(|rest| rest.starts_with('/'))
            })
        };
        for (root, module) in index.go_modules() {
            if !root.is_empty() && holds_files(root) {
                let (name, root) = (module.to_owned(), root.to_owned());
                self.push(name, BuildUnitKind::Go, root, Vec::new());
            }
        }
        for root in index.python_projects() {
            if root.is_empty() || !holds_files(root) {
                continue;
            }
            let Some(name) = fs::read_to_string(self.root.join(root).join("pyproject.toml"))
                .ok()
                .and_then(|raw| pyproject_name(&raw))
            else {
                continue;
            };
            self.push(name, BuildUnitKind::Python, root.to_owned(), Vec::new());
        }
        for (root, name) in index.mix_projects() {
            if !root.is_empty() && holds_files(root) {
                self.push(
                    name.to_owned(),
                    BuildUnitKind::Mix,
                    root.to_owned(),
                    Vec::new(),
                );
            }
        }
    }
}

fn expand_member_pattern(repo_root: &Path, pattern: &str) -> Vec<String> {
    let trimmed = pattern.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.starts_with('!') {
        return Vec::new();
    }
    if let Some(prefix) = trimmed.strip_suffix("/*") {
        let dir = repo_root.join(prefix);
        let Ok(entries) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir())
                && let Some(name) = entry.file_name().to_str()
                && !name.starts_with('.')
            {
                out.push(if prefix.is_empty() {
                    name.to_owned()
                } else {
                    format!("{prefix}/{name}")
                });
            }
        }
        out.sort();
        out
    } else if !trimmed.contains('*') && repo_root.join(trimmed).is_dir() {
        vec![trimmed.to_owned()]
    } else {
        Vec::new()
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PackageExports {
    Single(String),
    Map(BTreeMap<String, serde::de::IgnoredAny>),
    Other(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PackageWorkspaces {
    List(Vec<String>),
    Object {
        #[serde(default)]
        packages: Vec<String>,
    },
    Other(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
struct PackageJson {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    exports: Option<PackageExports>,
    #[serde(default)]
    workspaces: Option<PackageWorkspaces>,
}

impl PackageJson {
    fn export_keys(&self) -> Vec<String> {
        match &self.exports {
            Some(PackageExports::Map(map)) => map.keys().take(12).cloned().collect(),
            Some(PackageExports::Single(s)) => vec![s.clone()],
            _ => Vec::new(),
        }
    }

    fn workspace_patterns(self) -> Vec<String> {
        match self.workspaces {
            Some(PackageWorkspaces::List(list)) => list,
            Some(PackageWorkspaces::Object { packages }) => packages,
            _ => Vec::new(),
        }
    }
}

/// The project name a `pyproject.toml` declares, from `[project]` or `[tool.poetry]`.
fn pyproject_name(raw: &str) -> Option<String> {
    let doc = raw.parse::<toml::Table>().ok()?;
    doc.get("project")
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
        .or_else(|| {
            doc.get("tool")
                .and_then(|t| t.get("poetry"))
                .and_then(|p| p.get("name"))
                .and_then(toml::Value::as_str)
        })
        .map(str::to_owned)
}

fn discover_codeowners(repo_root: &Path) -> (Option<String>, Vec<CodeOwnerRule>) {
    for rel in [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"] {
        let path = repo_root.join(rel);
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let mut rules = Vec::new();
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let mut parts = trimmed.split_whitespace();
            let Some(pattern) = parts.next() else {
                continue;
            };
            let owners: Vec<String> = parts
                .take_while(|tok| !tok.starts_with('#'))
                .map(str::to_owned)
                .collect();
            if !owners.is_empty() {
                rules.push(CodeOwnerRule {
                    pattern: pattern.to_owned(),
                    owners,
                });
            }
        }
        return (Some(rel.to_owned()), rules);
    }
    (None, Vec::new())
}
