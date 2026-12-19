//! Build units and repository ownership rules for `ael scan`.

use std::path::Path;

use ael_ast::{DirSource, ProbeStatus, RepoPath, SourceEntry, SourceSet, normalize_repo_path};
use ael_langs::SymbolIndex;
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
        let (index, _) = ael_langs::builtins().manifests_only(repo_root);
        Self::from_index(repo_root, &index)
    }

    pub(crate) fn from_index(repo_root: &Path, index: &SymbolIndex) -> Self {
        let (codeowners_file, codeowners) = discover_codeowners(repo_root);
        let mut facts = Self {
            units: index
                .build_units()
                .into_iter()
                .map(|unit| project_unit(repo_root, unit))
                .collect(),
            codeowners_file,
            codeowners,
        };
        facts.sort_units();
        facts
    }

    fn sort_units(&mut self) {
        self.units
            .sort_by(|a, b| a.root.cmp(&b.root).then_with(|| a.name.cmp(&b.name)));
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

fn project_unit(root: &Path, unit: ael_ast::CoreBuildUnit) -> BuildUnit {
    BuildUnit {
        kind: unit.kind.to_owned(),
        name: unit.name.unwrap_or_else(|| {
            root.join(unit.root.as_str())
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        }),
        root: if unit.root.is_empty() {
            ".".into()
        } else {
            unit.root.to_string()
        },
        exports: unit.exports.into_iter().take(12).collect(),
    }
}

fn discover_codeowners(repo_root: &Path) -> (Option<String>, Vec<CodeOwnerRule>) {
    let source = DirSource::new(repo_root);
    for rel in [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"] {
        let entry = SourceEntry {
            path: RepoPath::new(rel),
            content: None,
        };
        let Ok(bytes) = source.read(&entry) else {
            if source.probe(&entry.path) == ProbeStatus::Absent
                && repo_root
                    .join(rel)
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
            {
                continue;
            }
            break;
        };
        let Ok(raw) = std::str::from_utf8(&bytes) else {
            break;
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

#[cfg(test)]
mod tests {
    use super::BuildUnit;

    #[test]
    fn build_unit_roundtrips_arbitrary_sixth_ecosystem_kind() {
        let raw = r#"{"name":"kernel","kind":"bazel","root":"packages/kernel","exports":["//packages/kernel"]}"#;
        let unit: BuildUnit = serde_json::from_str(raw).expect("open string kind must deserialize");
        assert_eq!(unit.kind, "bazel");
        let encoded = serde_json::to_value(&unit).unwrap();
        assert_eq!(encoded["kind"], "bazel");
        let schema = serde_json::to_value(schemars::schema_for!(BuildUnit)).unwrap();
        assert_eq!(
            schema["properties"]["kind"],
            serde_json::json!({"type": "string"})
        );
        let mut invalid = encoded;
        invalid["kind"] = 42.into();
        assert!(serde_json::from_value::<BuildUnit>(invalid).is_err());
    }
}
