use super::*;
use ael_ast::RepoPath;
use ael_ast::core::{
    CoreBuildUnit, ModelLoad, NameCandidate, ProjectModel, ProjectModelId, UnitInclusion,
};
use ael_ast::project_model::{LoadInput, ManifestIssue, ManifestPattern, ManifestStatus};

pub(crate) const PYPROJECT_MODEL_ID: ProjectModelId = ProjectModelId::new("pyproject");

pub(crate) struct PyProjectModel;

#[derive(Default, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct PythonProjects(pub(super) BTreeMap<String, PythonProject>);

#[derive(Clone, Default, Debug, PartialEq, Eq, serde::Serialize)]
pub(super) struct PythonProject {
    project_name: Option<String>,
    name: Option<String>,
    incomplete: bool,
}

impl PythonProjects {
    fn read(
        &mut self,
        path: &RepoPath,
        issues: &mut Vec<ManifestIssue>,
        source: Result<&str, String>,
    ) -> Result<(), String> {
        let (dir, _) = path.rsplit_once('/').unwrap_or(("", path));
        let project = self.0.entry(dir.into()).or_default();
        let doc = toml::from_str::<toml::Value>(source?).map_err(|e| e.to_string())?;
        let name = doc
            .get("project")
            .and_then(|t| t.get("name"))
            .and_then(toml::Value::as_str);
        project.name = name
            .or_else(|| doc.get("tool")?.get("poetry")?.get("name")?.as_str())
            .map(str::to_owned);
        project.project_name = name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let Some(table) = doc.get("project") else {
            return Ok(());
        };
        let table = table.as_table().ok_or("expected project table")?;
        let strings = |entries: &toml::Value| {
            entries
                .as_array()
                .is_some_and(|items| items.iter().all(toml::Value::is_str))
        };
        if table.get("dependencies").is_some_and(|v| !strings(v))
            || table.get("optional-dependencies").is_some_and(|v| {
                !v.as_table()
                    .is_some_and(|groups| groups.values().all(strings))
            })
        {
            return Err("expected arrays of dependency strings".into());
        }
        let mut issue = |message| {
            project.incomplete = true;
            issues.push(ManifestIssue {
                path: path.clone(),
                operation: "parse",
                message,
            });
        };
        if let Some(dynamic) = table.get("dynamic") {
            let dependency_field = |field: &toml::Value| {
                matches!(
                    field.as_str(),
                    Some("dependencies" | "optional-dependencies")
                )
            };
            match dynamic.as_array() {
                None => issue("project.dynamic: expected an array".into()),
                Some(fields) if fields.iter().any(dependency_field) => {
                    issue("project.dynamic: dependencies unavailable from snapshot".into());
                }
                Some(_) => {}
            }
        }
        Ok(())
    }
}

impl ProjectModel for PyProjectModel {
    type Loaded = PythonProjects;
    fn id(&self) -> ProjectModelId {
        PYPROJECT_MODEL_ID
    }

    fn build_unit_kind(&self) -> &'static str {
        "python"
    }

    fn manifests(&self) -> &'static [ManifestPattern] {
        &[ManifestPattern::Exact("pyproject.toml")]
    }

    fn load(&self, input: &LoadInput<'_>) -> ModelLoad<Self::Loaded> {
        let mut out = ModelLoad::<Self::Loaded>::default();
        for (path, bytes) in input.manifests {
            let parsed = RepoPath::parse(path)
                .map_err(|e| e.to_string())
                .and_then(|_| {
                    let source =
                        std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
                            .map_err(|e| e.to_string());
                    out.data.read(path, &mut out.issues, source)
                });
            match parsed {
                Ok(()) => {
                    out.statuses.insert(path.clone(), ManifestStatus::Parsed);
                }
                Err(reason) => out.reject(path.clone(), reason),
            }
        }
        out
    }

    fn fingerprint(&self, loaded: &ModelLoad<Self::Loaded>) -> [u8; 32] {
        ael_ast::StableDigest::serde(&(&loaded.data, &loaded.statuses))
    }

    fn build_units(&self, loaded: &ModelLoad<Self::Loaded>) -> Vec<CoreBuildUnit> {
        loaded
            .data
            .0
            .iter()
            .map(|(dir, item)| CoreBuildUnit {
                kind: self.build_unit_kind(),
                root: RepoPath::new(dir),
                name: item.name.clone(),
                exports: vec![],
                complete: !loaded.issues.iter().any(|issue| {
                    ael_ast::model::valid_file_path(&issue.path)
                        && ael_ast::paths::dir_of(&issue.path) == dir
                }),
                inclusion: if dir.is_empty() {
                    UnitInclusion::Always
                } else {
                    UnitInclusion::NeedsProductionSources
                },
            })
            .collect()
    }

    fn project_name(&self, loaded: &ModelLoad<Self::Loaded>) -> Option<NameCandidate> {
        Some(NameCandidate {
            priority: 40,
            name: loaded.data.0.get("")?.project_name.clone()?,
        })
    }
}
