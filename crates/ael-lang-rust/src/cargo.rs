use ael_ast::{
    RepoPath,
    core::{
        CoreBuildUnit, ManifestFiles, ModelLoad, NameCandidate, ProjectModel, ProjectModelId,
        UnitInclusion,
    },
    project_model::{ManifestIssue, ManifestPattern, ManifestStatus, manifest_parts},
};
use globset::GlobSet;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub(crate) const CARGO_MODEL_ID: ProjectModelId = ProjectModelId::new("cargo");
#[derive(Clone, Default)]
pub(crate) struct CargoModel;

impl ProjectModel for CargoModel {
    type Loaded = CargoData;
    type FileCache = Parsed;
    fn id(&self) -> ProjectModelId {
        CARGO_MODEL_ID
    }
    fn manifests(&self) -> &'static [ManifestPattern] {
        &[ManifestPattern::Exact("Cargo.toml")]
    }
    fn load(&self, files: &ManifestFiles<Parsed>) -> ModelLoad<CargoData> {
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

pub(crate) struct Parsed {
    manifest: Result<CargoManifest, String>,
    name: Option<String>,
}
impl Parsed {
    fn new(path: &RepoPath, bytes: &[u8]) -> Self {
        let bytes = ael_ast::strip_utf8_bom(bytes);
        let table = std::str::from_utf8(bytes)
            .map_err(|e| e.to_string())
            .and_then(|text| toml::from_str::<toml::Table>(text).map_err(|e| e.to_string()));
        let name = (path.as_str() == "Cargo.toml")
            .then(|| {
                let table = table.as_ref().ok()?;
                let pkg = table.get("package").or_else(|| table.get("project"))?;
                let name = pkg.get("name")?.as_str()?.trim();
                (!name.is_empty()).then(|| name.to_owned())
            })
            .flatten();
        let manifest = RepoPath::parse(path)
            .map_err(|e| e.to_string())
            .and(table)
            .and_then(|table| parse_cargo_table(manifest_parts(path).0, table));
        Self { manifest, name }
    }
}
#[derive(Default, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct CargoData {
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
            let Ok(relative) = Path::new(dir).strip_prefix(root) else {
                continue;
            };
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
            let Some(workspace) = self
                .cargo_manifests
                .get(root)
                .and_then(|manifest| manifest.workspace.as_ref())
            else {
                continue;
            };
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

type DepsTable = BTreeMap<String, RawDep>;

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawManifest {
    #[serde(alias = "project")]
    package: Option<RawPackage>,
    lib: Option<RawTarget>,
    #[serde(rename = "test")]
    tests: Vec<RawTarget>,
    #[serde(rename = "bench")]
    benches: Vec<RawTarget>,
    #[serde(rename = "example")]
    examples: Vec<RawTarget>,
    #[serde(flatten)]
    deps: RawDeps,
    target: BTreeMap<String, RawDeps>,
    workspace: Option<RawWorkspace>,
}

#[derive(Deserialize)]
struct RawPackage {
    name: String,
    #[serde(flatten)]
    fields: BTreeMap<String, toml::Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawTarget {
    name: Option<String>,
    path: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawDeps {
    dependencies: DepsTable,
    #[serde(rename = "dev-dependencies")]
    dev_dependencies: DepsTable,
    #[serde(rename = "dev_dependencies")]
    dev_dependencies_underscore: DepsTable,
    #[serde(rename = "build-dependencies")]
    build_dependencies: DepsTable,
    #[serde(rename = "build_dependencies")]
    build_dependencies_underscore: DepsTable,
}

impl RawDeps {
    fn collect(&self, dir: &str, out: &mut Vec<CargoDep>) {
        use CargoDepKind::{Build, Dev, Normal};
        for (kind, primary, alias) in [
            (Normal, &self.dependencies, None),
            (
                Dev,
                &self.dev_dependencies,
                Some(&self.dev_dependencies_underscore),
            ),
            (
                Build,
                &self.build_dependencies,
                Some(&self.build_dependencies_underscore),
            ),
        ] {
            let table = if primary.is_empty() {
                alias.unwrap_or(primary)
            } else {
                primary
            };
            for (key, dep) in table {
                out.push(CargoDep {
                    kind,
                    import_ident: key.replace('-', "_"),
                    target: dep.to_target(dir, key, true),
                });
            }
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawWorkspace {
    members: Option<Vec<String>>,
    exclude: Vec<String>,
    package: BTreeMap<String, toml::Value>,
    dependencies: DepsTable,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawDep {
    Simple(String),
    Detailed(RawDepDetail),
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct RawDepDetail {
    path: Option<String>,
    package: Option<String>,
    workspace: Option<bool>,
}

impl RawDep {
    fn to_target(&self, dir: &str, key: &str, allow_workspace: bool) -> CargoDepTarget {
        match self {
            Self::Simple(version) => {
                let _ = version.as_str();
                CargoDepTarget::External {
                    package_name: key.to_owned(),
                }
            }
            Self::Detailed(detail) => {
                let package = detail.package.clone();
                if allow_workspace && detail.workspace == Some(true) {
                    return CargoDepTarget::Workspace {
                        workspace_dep_key: package.unwrap_or_else(|| key.to_owned()),
                        renamed: detail.package.is_some(),
                    };
                }
                if let Some(path) = detail.path.as_deref()
                    && let Some(dir) = cargo_path(dir, path)
                {
                    return CargoDepTarget::LocalPath { dir, package };
                }
                CargoDepTarget::External {
                    package_name: package.unwrap_or_else(|| key.to_owned()),
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn parse_cargo_manifest(dir: &str, bytes: &[u8]) -> Result<CargoManifest, String> {
    let text = std::str::from_utf8(ael_ast::strip_utf8_bom(bytes)).map_err(|e| e.to_string())?;
    let table: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
    parse_cargo_table(dir, table)
}

fn parse_cargo_table(dir: &str, table: toml::Table) -> Result<CargoManifest, String> {
    let raw: RawManifest = toml::Value::Table(table)
        .try_into()
        .map_err(|error| error.to_string())?;
    let package = if let Some(pkg) = raw.package {
        let lib = raw.lib.as_ref();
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
        for product in raw.tests.iter().chain(&raw.benches) {
            if let Some(path) = product.path.as_deref()
                && let Some(norm) = cargo_path(dir, path)
            {
                test_targets.insert(norm);
            }
        }
        let mut example_targets = BTreeSet::new();
        for product in &raw.examples {
            if let Some(path) = product.path.as_deref()
                && let Some(norm) = cargo_path(dir, path)
            {
                example_targets.insert(norm);
            }
        }
        let inherited_fields = pkg
            .fields
            .into_iter()
            .filter(|(key, value)| {
                key.as_str() != "metadata"
                    && value.get("workspace").and_then(toml::Value::as_bool) == Some(true)
            })
            .map(|(key, _)| key)
            .collect();
        let mut dependencies = Vec::new();
        raw.deps.collect(dir, &mut dependencies);
        for target in raw.target.values() {
            target.collect(dir, &mut dependencies);
        }
        Some(CargoPackageDecl {
            inherited_fields,
            package_name: pkg.name,
            lib_ident,
            lib_path,
            dependencies,
            test_targets,
            example_targets,
        })
    } else {
        None
    };
    let workspace = raw.workspace.map(|ws| CargoWorkspaceDecl {
        members: ws.members,
        exclude: ws.exclude,
        package_fields: ws.package.into_keys().collect(),
        dependencies: ws
            .dependencies
            .into_iter()
            .map(|(key, dep)| {
                let target = dep.to_target(dir, &key, false);
                (key, target)
            })
            .collect(),
    });
    Ok(CargoManifest { package, workspace })
}
