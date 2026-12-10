//! Top-down build manifest (`Cargo.toml`, `package.json`, `go.mod`, `pyproject.toml`) and
//! `CODEOWNERS` discovery for `ael scan`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use ael_ast::normalize_repo_path;
use serde::{Deserialize, Serialize};

/// A build/package unit discovered from repository manifests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct BuildUnit {
    pub name: String,
    pub kind: String,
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
        let mut units = Vec::new();
        let mut seen = BTreeSet::new();

        discover_cargo(repo_root, &mut units, &mut seen);
        discover_package_json(repo_root, &mut units, &mut seen);
        discover_go_mod(repo_root, &mut units, &mut seen);
        discover_pyproject(repo_root, &mut units, &mut seen);

        units.sort_by(|a, b| a.root.cmp(&b.root).then_with(|| a.name.cmp(&b.name)));
        let (codeowners_file, codeowners) = discover_codeowners(repo_root);
        Self {
            units,
            codeowners_file,
            codeowners,
        }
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

fn push_unit(
    units: &mut Vec<BuildUnit>,
    seen: &mut BTreeSet<(String, String)>,
    name: String,
    kind: &str,
    root: String,
    exports: Vec<String>,
) {
    let norm_root = if root.is_empty() {
        ".".to_owned()
    } else {
        normalize_repo_path(&root).into_owned()
    };
    if seen.insert((kind.to_owned(), norm_root.clone())) {
        units.push(BuildUnit {
            name,
            kind: kind.to_owned(),
            root: norm_root,
            exports,
        });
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

fn discover_cargo(
    repo_root: &Path,
    units: &mut Vec<BuildUnit>,
    seen: &mut BTreeSet<(String, String)>,
) {
    let manifest_path = repo_root.join("Cargo.toml");
    let Ok(raw) = fs::read_to_string(&manifest_path) else {
        return;
    };
    let Ok(doc) = raw.parse::<toml::Value>() else {
        return;
    };
    if let Some(members) = doc
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
    {
        for member in members.iter().filter_map(toml::Value::as_str) {
            for rel_dir in expand_member_pattern(repo_root, member) {
                let member_toml = repo_root.join(&rel_dir).join("Cargo.toml");
                if let Ok(mraw) = fs::read_to_string(&member_toml)
                    && let Ok(mdoc) = mraw.parse::<toml::Value>()
                {
                    let name = mdoc
                        .get("package")
                        .and_then(|p| p.get("name"))
                        .and_then(toml::Value::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| {
                            rel_dir.rsplit('/').next().unwrap_or(&rel_dir).to_owned()
                        });
                    push_unit(units, seen, name, "cargo", rel_dir, Vec::new());
                }
            }
        }
    }
    if let Some(name) = doc
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
    {
        push_unit(
            units,
            seen,
            name.to_owned(),
            "cargo",
            ".".to_owned(),
            Vec::new(),
        );
    }
}

fn package_json_exports(doc: &serde_json::Value) -> Vec<String> {
    let mut exports = Vec::new();
    match doc.get("exports") {
        Some(serde_json::Value::Object(map)) => {
            for key in map.keys().take(12) {
                exports.push(key.clone());
            }
        }
        Some(serde_json::Value::String(s)) => exports.push(s.clone()),
        _ => {}
    }
    exports
}

fn discover_package_json(
    repo_root: &Path,
    units: &mut Vec<BuildUnit>,
    seen: &mut BTreeSet<(String, String)>,
) {
    let pkg_path = repo_root.join("package.json");
    let Ok(raw) = fs::read_to_string(&pkg_path) else {
        return;
    };
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return;
    };
    let workspace_patterns: Vec<String> = match doc.get("workspaces") {
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned)
            .collect(),
        Some(serde_json::Value::Object(obj)) => obj
            .get("packages")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    };
    for pattern in workspace_patterns {
        for rel_dir in expand_member_pattern(repo_root, &pattern) {
            let member_pkg = repo_root.join(&rel_dir).join("package.json");
            if let Ok(mraw) = fs::read_to_string(&member_pkg)
                && let Ok(mdoc) = serde_json::from_str::<serde_json::Value>(&mraw)
            {
                let name = mdoc
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| rel_dir.rsplit('/').next().unwrap_or(&rel_dir).to_owned());
                let exports = package_json_exports(&mdoc);
                push_unit(units, seen, name, "npm", rel_dir, exports);
            }
        }
    }
    if let Some(name) = doc.get("name").and_then(serde_json::Value::as_str) {
        let exports = package_json_exports(&doc);
        push_unit(units, seen, name.to_owned(), "npm", ".".to_owned(), exports);
    }
}

fn discover_go_mod(
    repo_root: &Path,
    units: &mut Vec<BuildUnit>,
    seen: &mut BTreeSet<(String, String)>,
) {
    let go_mod = repo_root.join("go.mod");
    let Ok(raw) = fs::read_to_string(&go_mod) else {
        return;
    };
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("module ") {
            let name = rest.trim().trim_matches('"').to_owned();
            if !name.is_empty() {
                push_unit(units, seen, name, "go", ".".to_owned(), Vec::new());
            }
            break;
        }
    }
}

fn discover_pyproject(
    repo_root: &Path,
    units: &mut Vec<BuildUnit>,
    seen: &mut BTreeSet<(String, String)>,
) {
    let pyproject = repo_root.join("pyproject.toml");
    let Ok(raw) = fs::read_to_string(&pyproject) else {
        return;
    };
    let Ok(doc) = raw.parse::<toml::Value>() else {
        return;
    };
    let name = doc
        .get("project")
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
        .or_else(|| {
            doc.get("tool")
                .and_then(|t| t.get("poetry"))
                .and_then(|p| p.get("name"))
                .and_then(toml::Value::as_str)
        });
    if let Some(name) = name {
        push_unit(
            units,
            seen,
            name.to_owned(),
            "python",
            ".".to_owned(),
            Vec::new(),
        );
    }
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
