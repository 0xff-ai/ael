use ael_ast::{
    RepoPath,
    core::{
        CoreBuildUnit, ManifestFiles, ModelLoad, NameCandidate, ProjectModel, ProjectModelId,
        UnitInclusion,
    },
    project_model::{LoadInput, ManifestIssue, ManifestPattern, ManifestStatus, manifest_parts},
};
use cargo_toml::{Dependency, Value};
use globset::GlobSet;
use std::{
    cell::LazyCell,
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub const CARGO_MODEL_ID: ProjectModelId = ProjectModelId::new("cargo");
#[derive(Clone, Default)]
pub struct CargoModel;

impl ProjectModel for CargoModel {
    type Loaded = CargoData;
    type FileCache = Parsed;
    fn id(&self) -> ProjectModelId {
        CARGO_MODEL_ID
    }
    fn manifests(&self) -> &'static [ManifestPattern] {
        &[ManifestPattern::Exact("Cargo.toml")]
    }
    fn load(&self, input: &LoadInput<'_>) -> ModelLoad<CargoData> {
        let mut out = ModelLoad::default();
        for (path, bytes) in input.manifests {
            out.add(path, &Parsed::new(path, bytes));
        }
        out.finish();
        out
    }
    fn load_files(&self, files: &ManifestFiles<Parsed>) -> ModelLoad<CargoData> {
        let mut out = ModelLoad::default();
        for (path, parsed) in files.get_or_parse_all(Parsed::new) {
            out.add(path, parsed);
        }
        out.finish();
        out
    }
    fn project_name(&self, loaded: &ModelLoad<CargoData>) -> Option<NameCandidate> {
        Some(NameCandidate {
            priority: 10,
            name: loaded.data.root_name.clone()?,
        })
    }
    fn build_units(&self, loaded: &ModelLoad<CargoData>) -> Vec<CoreBuildUnit> {
        let data = &loaded.data;
        let incomplete: BTreeSet<_> = loaded.issues.iter().map(|i| &i.path).collect();
        loaded
            .statuses
            .keys()
            .filter(|p| RepoPath::is_valid(p))
            .filter_map(|path| {
                let dir = manifest_parts(path).0;
                (dir.is_empty()
                    || data.members.contains(dir)
                        && data.workspace_roots.get(dir).is_some_and(String::is_empty))
                .then(|| CoreBuildUnit {
                    root: RepoPath::new(dir),
                    kind: self.build_unit_kind(),
                    name: data.package(dir).map(|p| p.package_name.clone()),
                    exports: vec![],
                    complete: !incomplete.contains(path),
                    inclusion: UnitInclusion::Always,
                })
            })
            .collect()
    }
}

pub struct Parsed {
    manifest: Result<CargoManifest, String>,
    name: Option<String>,
}
impl Parsed {
    fn new(path: &RepoPath, bytes: &[u8]) -> Self {
        let bytes = ael_ast::strip_utf8_bom(bytes);
        let name = (path.as_str() == "Cargo.toml")
            .then(|| {
                let table = std::str::from_utf8(bytes)
                    .ok()?
                    .parse::<toml::Table>()
                    .ok()?;
                let name = table.get("package")?.get("name")?.as_str()?.trim();
                (!name.is_empty()).then(|| name.to_owned())
            })
            .flatten();
        let manifest = RepoPath::parse(path)
            .map_err(|e| e.to_string())
            .and_then(|_| parse_cargo_manifest(manifest_parts(path).0, bytes));
        Self { manifest, name }
    }
}
#[derive(Default, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CargoData {
    root_name: Option<String>,
    #[serde(skip)]
    workspace_roots: BTreeMap<String, String>,
    #[serde(skip)]
    members: BTreeSet<String>,
    pub(crate) cargo_manifests: BTreeMap<String, CargoManifest>,
    pub(crate) cargo_manifest_errors: BTreeMap<String, String>,
}

trait CargoLoadExt {
    fn add(&mut self, path: &RepoPath, parsed: &Parsed);
    fn finish(&mut self);
}

impl CargoLoadExt for ModelLoad<CargoData> {
    fn add(&mut self, path: &RepoPath, parsed: &Parsed) {
        if path.as_str() == "Cargo.toml" {
            self.data.root_name.clone_from(&parsed.name);
        }
        let dir = manifest_parts(path).0.to_owned();
        match &parsed.manifest {
            Ok(m) => {
                self.data.cargo_manifests.insert(dir, m.clone());
                self.statuses.insert(path.clone(), ManifestStatus::Parsed);
            }
            Err(reason) => {
                self.data.cargo_manifest_errors.insert(dir, reason.clone());
                self.reject(path.clone(), reason.clone());
            }
        }
    }

    // Only the syntax projection is reusable across snapshots. Membership,
    // inherited values and path dependency names depend on other manifests.
    fn finish(&mut self) {
        let mut workspaces = BTreeMap::new();
        let data = &mut self.data;
        let mut rejected = Vec::new();
        for (dir, manifest) in &data.cargo_manifests {
            let Some(workspace) = &manifest.workspace else {
                continue;
            };
            match CargoMembers::new(workspace) {
                Ok(members) => {
                    workspaces.insert(dir.clone(), members);
                }
                Err(reason) => {
                    data.cargo_manifest_errors.insert(dir.clone(), reason);
                    rejected.push(dir.clone());
                }
            }
        }
        data.establish_members(&workspaces);
        for (dir, manifest) in &data.cargo_manifests {
            if !data.members.contains(dir)
                && manifest
                    .package
                    .as_ref()
                    .is_some_and(|p| !p.inherited_fields.is_empty())
                && !data.cargo_manifest_errors.contains_key(dir)
            {
                data.cargo_manifest_errors.insert(
                    dir.clone(),
                    "inherited package fields without a workspace".into(),
                );
                rejected.push(dir.clone());
            }
        }
        for dir in rejected {
            self.data.cargo_manifests.remove(&dir);
            self.reject(
                RepoPath::from_path(&Path::new(&dir).join("Cargo.toml")),
                self.data.cargo_manifest_errors[&dir].clone(),
            );
        }
        for (path, status) in &self.statuses {
            if !matches!(status, ManifestStatus::Parsed) {
                continue;
            }
            let dir = manifest_parts(path).0;
            if let Err(message) = self.data.validate_package(dir) {
                self.issues.push(ManifestIssue {
                    path: path.clone(),
                    operation: "resolve",
                    message,
                });
            }
        }
    }
}

struct CargoMembers {
    include: Option<GlobSet>,
    exclude: GlobSet,
}

impl CargoMembers {
    fn new(workspace: &CargoWorkspaceDecl) -> Result<Self, String> {
        Ok(Self {
            include: workspace
                .members
                .as_deref()
                .map(|patterns| ael_ast::workspace_globs(patterns.iter().map(String::as_str)))
                .transpose()?,
            exclude: ael_ast::workspace_globs(workspace.exclude.iter().map(String::as_str))?,
        })
    }
}

impl CargoData {
    fn establish_members(&mut self, workspaces: &BTreeMap<String, CargoMembers>) {
        let mut eligible = BTreeMap::new();
        let mut pending = Vec::new();
        for dir in self.cargo_manifests.keys() {
            let Some((root, rules)) = Path::new(dir)
                .ancestors()
                .filter_map(Path::to_str)
                .take_while(|ancestor| !self.cargo_manifest_errors.contains_key(*ancestor))
                .find_map(|ancestor| workspaces.get_key_value(ancestor))
            else {
                continue;
            };
            let relative = Path::new(dir).strip_prefix(root).unwrap();
            if dir != root && relative.ancestors().any(|a| rules.exclude.is_match(a)) {
                continue;
            }
            eligible.insert(dir, root);
            if dir == root
                || rules
                    .include
                    .as_ref()
                    .is_some_and(|set| set.is_match(relative))
            {
                pending.push((dir, root));
            } else if rules.include.is_none() {
                // Dependency-only tables still inform routing, even when they
                // do not establish membership for workspace scanning.
                self.workspace_roots.insert(dir.clone(), root.clone());
            }
        }
        // In-tree path dependencies of members are themselves members.
        while let Some((dir, root)) = pending.pop() {
            if !self.members.insert(dir.clone()) {
                continue;
            }
            self.workspace_roots.insert(dir.clone(), root.clone());
            let Some(package) = &self.cargo_manifests[dir].package else {
                continue;
            };
            let workspace = self.cargo_manifests[root].workspace.as_ref().unwrap();
            for dep in &package.dependencies {
                if let Ok(CargoDepTarget::LocalPath { dir, .. }) =
                    dep.target.resolve(Some(workspace))
                    && eligible.get(dir) == Some(&root)
                {
                    pending.push((dir, root));
                }
            }
        }
    }

    pub(crate) fn workspace(&self, dir: &str) -> Option<&CargoWorkspaceDecl> {
        self.cargo_manifests
            .get(self.workspace_roots.get(dir)?)?
            .workspace
            .as_ref()
    }

    pub(super) fn package(&self, dir: &str) -> Option<&CargoPackageDecl> {
        self.cargo_manifests.get(dir)?.package.as_ref()
    }

    fn validate_package(&self, dir: &str) -> Result<(), String> {
        let Some(pkg) = self.package(dir) else {
            return Ok(());
        };
        let workspace = self.workspace(dir).filter(|_| self.members.contains(dir));
        for field in &pkg.inherited_fields {
            if !workspace.is_some_and(|ws| ws.package_fields.contains(field)) {
                return Err(format!("cannot inherit workspace.package.{field}"));
            }
        }
        for dep in &pkg.dependencies {
            let target = dep
                .target
                .resolve(workspace)
                .map_err(|key| format!("cannot inherit workspace.dependencies.{key}"))?;
            if let CargoDepTarget::LocalPath { dir, package: None } = target
                && self.package(dir).is_none()
            {
                return Err(format!("missing package at {dir}/Cargo.toml"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) enum CargoDepTarget {
    /// Local path relative to the declaring manifest, including for workspace dependencies.
    LocalPath {
        /// Normalized repository-relative package directory, empty for the repository root.
        dir: String,
        /// Declared package name when renamed via `package`.
        package: Option<String>,
    },
    /// Inherited from the nearest enclosing workspace.
    Workspace {
        /// Raw workspace key, before Rust identifier normalization.
        workspace_dep_key: String,
        renamed: bool,
    },
    /// Registry, Git or out-of-repository dependency.
    External { package_name: String },
}

impl CargoDepTarget {
    pub(super) fn resolve<'a>(
        &'a self,
        workspace: Option<&'a CargoWorkspaceDecl>,
    ) -> Result<&'a Self, &'a str> {
        match self {
            Self::Workspace {
                workspace_dep_key: key,
                ..
            } => workspace.and_then(|ws| ws.dependencies.get(key)).ok_or(key),
            target => Ok(target),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub(crate) enum CargoDepKind {
    Normal,
    Dev,
    Build,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct CargoDep {
    pub kind: CargoDepKind,
    /// Normalized dependency key. Unrenamed path dependencies use the target library name.
    pub import_ident: String,
    pub target: CargoDepTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct CargoWorkspaceDecl {
    pub members: Option<Vec<String>>,
    pub exclude: Vec<String>,
    pub package_fields: BTreeSet<String>,
    /// Workspace dependencies keyed by raw dependency table key.
    pub dependencies: BTreeMap<String, CargoDepTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct CargoPackageDecl {
    pub inherited_fields: Vec<String>,
    pub package_name: String,
    pub lib_ident: String,
    /// Explicit library file relative to the repository, absent for the default src/lib.rs.
    pub lib_path: Option<String>,
    /// Normal, development and build dependencies, including target-specific declarations.
    pub dependencies: Vec<CargoDep>,
    /// Explicit `[[test]]` and `[[bench]]` target paths relative to the repository.
    pub test_targets: BTreeSet<String>,
    /// Explicit `[[example]]` target paths relative to the repository.
    pub example_targets: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct CargoManifest {
    pub package: Option<CargoPackageDecl>,
    pub workspace: Option<CargoWorkspaceDecl>,
}

fn cargo_path(dir: &str, path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    if path.starts_with('/') || path.as_bytes().get(1) == Some(&b':') {
        return None;
    }
    ael_ast::normalize_rel_path(dir, &path)
}

fn cargo_target(dir: &str, key: &str, dep: &Dependency) -> CargoDepTarget {
    let detail = dep.detail();
    let package = detail.and_then(|d| d.package.clone());
    if let Some(path) = detail.and_then(|d| d.path.as_deref())
        && let Some(dir) = cargo_path(dir, path)
    {
        return CargoDepTarget::LocalPath { dir, package };
    }
    CargoDepTarget::External {
        package_name: package.unwrap_or_else(|| key.to_owned()),
    }
}

fn inherited_target(table: &Value, key: &str) -> Result<CargoDepTarget, String> {
    let entry = table
        .get(key)
        .ok_or_else(|| format!("missing inherited dependency {key}"))?;
    let package = entry
        .get("package")
        .map(|v| {
            v.as_str()
                .ok_or_else(|| format!("invalid package for dependency {key}"))
        })
        .transpose()?;
    Ok(CargoDepTarget::Workspace {
        workspace_dep_key: package.unwrap_or(key).to_owned(),
        renamed: package.is_some(),
    })
}

fn cargo_dependencies<'a>(
    dir: &str,
    manifest: &cargo_toml::Manifest,
    text: &str,
    document: impl Fn() -> Result<&'a Value, String>,
) -> Result<Vec<CargoDep>, String> {
    use CargoDepKind::{Build, Dev, Normal};

    macro_rules! sections {
        ($owner:ident) => {
            [
                (("dependencies", None), Normal, &$owner.dependencies),
                (
                    ("dev-dependencies", Some("dev_dependencies")),
                    Dev,
                    &$owner.dev_dependencies,
                ),
                (
                    ("build-dependencies", Some("build_dependencies")),
                    Build,
                    &$owner.build_dependencies,
                ),
            ]
        };
    }
    let package = (None, sections!(manifest));
    let targets = manifest
        .target
        .iter()
        .map(|(platform, target)| (Some(platform), sections!(target)));
    let mut dependencies = Vec::new();
    for (platform, tables) in std::iter::once(package).chain(targets) {
        let raw_table = || {
            let doc = document()?;
            match platform {
                Some(name) => doc
                    .get("target")
                    .and_then(|t| t.get(name))
                    .ok_or_else(|| format!("missing Cargo target table {name}")),
                None => Ok(doc),
            }
        };
        for ((section, alias), kind, table) in tables {
            let raw_section = || {
                let raw = raw_table()?;
                Ok::<_, String>(raw.get(section).or_else(|| raw.get(alias?)))
            };
            let supplemental;
            let deps = if table.is_empty()
                && alias.is_some_and(|name| text.contains(name))
                && let Some(value) = raw_section()?
            {
                supplemental = value
                    .clone()
                    .try_into::<cargo_toml::DepsSet>()
                    .map_err(|e| e.to_string())?;
                &supplemental
            } else {
                table
            };
            for (key, dep) in deps {
                let target = if matches!(dep, Dependency::Inherited(d) if d.workspace) {
                    let raw =
                        raw_section()?.ok_or_else(|| format!("missing Cargo section {section}"))?;
                    inherited_target(raw, key)?
                } else {
                    cargo_target(dir, key, dep)
                };
                dependencies.push(CargoDep {
                    kind,
                    import_ident: key.replace('-', "_"),
                    target,
                });
            }
        }
    }
    Ok(dependencies)
}

/// Parse only snapshot bytes, without Cargo workspace or target discovery.
pub(crate) fn parse_cargo_manifest(dir: &str, bytes: &[u8]) -> Result<CargoManifest, String> {
    let manifest = cargo_toml::Manifest::from_slice(bytes).map_err(|error| error.to_string())?;
    // Keep the original table for explicit key presence, inherited dependency
    // aliases and underscore sections that cargo_toml normalizes or drops.
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let raw = LazyCell::new(|| text.parse().map(Value::Table).map_err(|e| format!("{e}")));
    let document = || raw.as_ref().map_err(Clone::clone);
    let package = if let Some(pkg) = &manifest.package {
        let lib = manifest.lib.as_ref();
        let lib_ident = lib
            .and_then(|lib| lib.name.as_deref())
            .unwrap_or(&pkg.name)
            .replace('-', "_");
        let lib_path = lib
            .and_then(|lib| lib.path.as_deref())
            .map(|path| {
                cargo_path(dir, path)
                    .ok_or_else(|| format!("library path outside repository: {path}"))
            })
            .transpose()?;
        let mut test_targets = BTreeSet::new();
        let mut example_targets = BTreeSet::new();
        for product in manifest.test.iter().chain(&manifest.bench) {
            if let Some(path) = product.path.as_deref()
                && let Some(norm) = cargo_path(dir, path)
            {
                test_targets.insert(norm);
            }
        }
        for product in &manifest.example {
            if let Some(path) = product.path.as_deref()
                && let Some(norm) = cargo_path(dir, path)
            {
                example_targets.insert(norm);
            }
        }
        Some(CargoPackageDecl {
            inherited_fields: if text.contains("workspace") {
                document()?
                    .get("package")
                    .and_then(Value::as_table)
                    .into_iter()
                    .flatten()
                    .filter(|(key, value)| {
                        key.as_str() != "metadata"
                            && value.get("workspace").and_then(Value::as_bool) == Some(true)
                    })
                    .map(|(key, _)| key.clone())
                    .collect()
            } else {
                Vec::new()
            },
            package_name: pkg.name.clone(),
            lib_ident,
            lib_path,
            dependencies: cargo_dependencies(dir, &manifest, text, document)?,
            test_targets,
            example_targets,
        })
    } else {
        None
    };
    let workspace = if let Some(ws) = manifest.workspace {
        let table = &document()?["workspace"];
        Some(CargoWorkspaceDecl {
            members: table.get("members").map(|_| ws.members),
            exclude: ws.exclude,
            package_fields: table
                .get("package")
                .and_then(Value::as_table)
                .into_iter()
                .flat_map(|t| t.keys().cloned())
                .collect(),
            dependencies: ws
                .dependencies
                .into_iter()
                .map(|(key, dep)| {
                    let target = cargo_target(dir, &key, &dep);
                    (key, target)
                })
                .collect(),
        })
    } else {
        None
    };
    Ok(CargoManifest { package, workspace })
}
