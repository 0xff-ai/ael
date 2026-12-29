use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use ael_ast::paths::{
    enclosing_dirs, escape_glob_path, has_dir_segment, nearest_ancestor, normalize_rel_path,
    normalize_repo_path, strip_utf8_bom,
};
use ael_ast::project_model::{ManifestPattern, ManifestStatus, manifest_parts, manifest_path};
use ael_ast::query::NodeExt;
use ael_ast::{
    CompiledGlobSet, CoreBuildUnit, ManifestFiles, ModelLoad, NameCandidate, ProjectModel,
    ProjectModelId, RepoPath, Role, UnitInclusion, strip_repo_prefix,
};
use tree_sitter::Node;

use super::{identifier, identifiers, literal, skip_trivia, ungroup};

pub(super) const ID: ProjectModelId = ProjectModelId::new("blood");

#[derive(Clone, Default)]
pub(super) struct BloodModel;

#[derive(Default, serde::Serialize)]
pub(super) struct Projects {
    workspaces: BTreeMap<String, Vec<String>>,
    pub packages: BTreeMap<String, Package>,
}

#[derive(serde::Serialize)]
pub(super) struct Package {
    pub name: String,
    src: String,
    deps: Vec<Dependency>,
    test_deps: Vec<Dependency>,
    unloaded: Pathspecs,
    batches: Vec<Batch>,
}

#[derive(serde::Serialize)]
struct Dependency {
    name: String,
    source: DepSource,
}

#[derive(serde::Serialize)]
enum DepSource {
    Workspace,
    Path(String),
    External,
}

#[derive(serde::Serialize)]
struct Batch {
    test: bool,
    std: bool,
    include: Pathspecs,
    exclude: Pathspecs,
}

#[derive(serde::Serialize)]
struct Pathspecs {
    entries: Vec<String>,
    #[serde(skip)]
    compiled: OnceLock<CompiledGlobSet>,
}

fn field<'t>(node: Node<'t>, src: &str, key: &str) -> Option<Node<'t>> {
    node.named_child_iter()
        .find(|n| {
            n.child_by_field_name("name")
                .and_then(|id| identifier(id, src))
                == Some(key)
        })?
        .child_by_field_name("value")
        .map(ungroup)
}

fn list<'t>(node: Node<'t>, src: &str, key: &str) -> impl Iterator<Item = Node<'t>> {
    field(node, src, key)
        .into_iter()
        .filter(|n| n.kind() == "list_expr")
        .flat_map(NodeExt::named_child_iter)
        .filter(|n| !n.is_extra())
        .map(ungroup)
}

fn string(node: Node<'_>, src: &str, key: &str) -> Option<String> {
    literal(field(node, src, key)?, src)
}

fn name(node: Node<'_>, src: &str) -> Result<String, String> {
    string(node, src, "name")
        .filter(|n| !n.is_empty())
        .ok_or_else(|| "expected a nonempty Blood package name".into())
}

fn pathspecs(owner: Node<'_>, src: &str, key: &str) -> Pathspecs {
    Pathspecs {
        entries: list(owner, src, key)
            .filter_map(|n| literal(n, src))
            .collect(),
        compiled: OnceLock::new(),
    }
}

impl Pathspecs {
    fn matches(&self, standalone: Option<(&Path, &str)>, path: &str) -> bool {
        // Only after all manifests load do we know if the package is standalone.
        self.compiled
            .get_or_init(|| {
                let base = standalone
                    .map(|(root, dir)| root.join(dir).to_string_lossy().replace('\\', "/"))
                    .filter(|base| !base.contains(".."));
                let mut patterns = Vec::new();
                for spec in &self.entries {
                    let mut entry = spec.as_str();
                    // Match the root suffix literally: Path::ends_with collapses internal slashes.
                    if let Some(base) = &base
                        && !spec.starts_with("./")
                        && let Some((i, _)) = spec.rmatch_indices('/').find(|(i, _)| {
                            base.trim_end_matches('/')
                                .strip_suffix(&spec[..*i])
                                .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('/'))
                        })
                    {
                        entry = &spec[i + 1..];
                    }
                    // Only stars are metacharacters. A literal path also selects its descendants.
                    if entry.contains('*') {
                        patterns.push(escape_glob_path(entry).replace("[*]", "*"));
                    } else {
                        let literal = normalize_repo_path(entry.strip_suffix('/').unwrap_or(entry));
                        // Blood matches these literally. Appending /** would select every file.
                        if matches!(literal.as_ref(), "" | ".") {
                            continue;
                        }
                        let path = escape_glob_path(&literal);
                        patterns.push(format!("{path}/**"));
                        patterns.push(path);
                    }
                }
                // Blood's * also matches subdirectories.
                CompiledGlobSet::compile_with(false, &patterns)
            })
            .is_match(path)
    }
}

fn manifest_source(src: &str) -> &str {
    let src = if src.starts_with("#!") {
        src.split_once(['\r', '\n']).map_or("", |(_, rest)| rest)
    } else {
        src
    };
    skip_trivia(src)
}

impl ProjectModel for BloodModel {
    type Loaded = Projects;
    type FileCache = ();

    fn id(&self) -> ProjectModelId {
        ID
    }

    fn manifests(&self) -> &'static [ManifestPattern] {
        &[
            ManifestPattern::Exact("package.blood"),
            ManifestPattern::Exact("workspace.blood"),
        ]
    }

    fn accepts_manifest(&self, path: &str, bytes: &[u8]) -> bool {
        // A nested workspace.blood can instead be a module (e.g. the compiler's own source).
        if !path.ends_with("/workspace.blood") {
            return true;
        }
        let Ok(src) = std::str::from_utf8(strip_utf8_bom(bytes)) else {
            return true;
        };
        let mut head = manifest_source(src);
        while let Some(rest) = head.strip_prefix('(') {
            head = skip_trivia(rest);
        }
        let head = head.strip_prefix('.').map_or(head, skip_trivia);
        head.strip_prefix("r#")
            .unwrap_or(head)
            .strip_prefix("Workspace")
            .is_some_and(|rest| {
                let mut rest = skip_trivia(rest);
                while let Some(tail) = rest.strip_prefix(')') {
                    rest = skip_trivia(tail);
                }
                rest.starts_with('{')
            })
    }

    fn load(&self, files: &ManifestFiles) -> ModelLoad<Projects> {
        ModelLoad::load(files, |projects: &mut Projects, _, path, src| {
            // A manifest is one expression. The grammar's top-level manifest rule
            // doesn't accept grouped constructors or implicit variants.
            let src = &format!("const spec: Manifest = {}", manifest_source(src?));
            let (dir, filename) = manifest_parts(path);
            let tree = super::parse_input(&tree_sitter_blood::LANGUAGE.into(), src)
                .ok_or("cannot parse Blood manifest")?;
            let root = tree.root_node();
            let manifest = root
                .first_named()
                .filter(|_| {
                    !root.has_error()
                        && root.named_child_iter().filter(|n| !n.is_extra()).count() == 1
                })
                .and_then(|n| n.child_by_field_name("value"))
                .map(ungroup)
                .filter(|n| n.kind() == "construct_expr")
                .ok_or_else(|| format!("invalid {filename}"))?;
            let tag = manifest
                .first_named()
                .filter(|n| matches!(n.kind(), "path" | "implicit_variant"))
                .map(|n| identifiers(n, src))
                .unwrap_or_default();
            if filename == "workspace.blood" {
                if tag != ["Workspace"]
                    || !field(manifest, src, "members").is_some_and(|n| n.kind() == "list_expr")
                {
                    return Err("expected Workspace with members".into());
                }
                projects.workspaces.insert(
                    dir.to_owned(),
                    list(manifest, src, "members")
                        .filter_map(|n| literal(n, src))
                        .filter_map(|member| normalize_rel_path("", &member))
                        .collect(),
                );
                return Ok(());
            }
            if tag != ["Package"] {
                return Err("expected Package".into());
            }
            let dependencies = |key| {
                list(manifest, src, key)
                    .map(|dep| {
                        let source =
                            field(dep, src, "source").map_or(DepSource::Workspace, |value| {
                                let head = if value.kind() == "construct_expr" {
                                    value.first_named().unwrap_or(value)
                                } else {
                                    value
                                };
                                // A Git path is relative to the fetched repository, not this package.
                                match identifiers(head, src).last().copied() {
                                    Some("Workspace") => DepSource::Workspace,
                                    Some("Path") => string(value, src, "path")
                                        .and_then(|p| normalize_rel_path(dir, &p))
                                        .map_or(DepSource::External, DepSource::Path),
                                    _ => DepSource::External,
                                }
                            });
                        Ok(Dependency {
                            name: name(dep, src)?,
                            source,
                        })
                    })
                    .collect::<Result<_, String>>()
            };
            let package = Package {
                name: name(manifest, src)?,
                src: normalize_rel_path("", &string(manifest, src, "src").unwrap_or_default())
                    .ok_or("invalid Blood source directory")?,
                deps: dependencies("deps")?,
                test_deps: dependencies("test_deps")?,
                unloaded: pathspecs(manifest, src, "unloaded"),
                batches: list(manifest, src, "batches")
                    .map(|batch| Batch {
                        std: string(batch, src, "name").as_deref() == Some("std"),
                        test: list(batch, src, "marks").any(|n| {
                            matches!(n.kind(), "implicit_variant" | "path")
                                && identifiers(n, src) == ["Test"]
                        }),
                        include: pathspecs(batch, src, "include"),
                        exclude: pathspecs(batch, src, "exclude"),
                    })
                    .collect(),
            };
            projects.packages.insert(dir.to_owned(), package);
            Ok(())
        })
    }

    fn build_units(&self, loaded: &ModelLoad<Projects>) -> Vec<CoreBuildUnit> {
        loaded
            .statuses
            .keys()
            .filter_map(|path| {
                let (dir, name) = manifest_parts(path);
                (name == "package.blood" && !loaded.data.grants_only(dir)).then(|| CoreBuildUnit {
                    root: RepoPath::new(dir),
                    kind: self.build_unit_kind(),
                    name: loaded.data.packages.get(dir).map(|p| p.name.clone()),
                    exports: vec![],
                    complete: !loaded.is_rejected(dir, name)
                        && !matches!(
                            enclosing_dirs(path).find_map(|root| loaded
                                .statuses
                                .get(manifest_path(root, "workspace.blood").as_str())),
                            Some(ManifestStatus::Rejected { .. })
                        ),
                    // A package may consist entirely of tests, with no production modules.
                    inclusion: UnitInclusion::Always,
                })
            })
            .collect()
    }

    fn project_name(&self, loaded: &ModelLoad<Projects>) -> Option<NameCandidate> {
        Some(NameCandidate {
            priority: 50,
            name: loaded.data.packages.get("")?.name.clone(),
        })
    }
}

impl Projects {
    // A root manifest can grant capabilities without enrolling "." as a source package.
    fn grants_only(&self, dir: &str) -> bool {
        self.workspaces.contains_key(dir) && self.workspace(dir).is_none()
    }

    // Only the final component may be a wildcard; punctuation in the parent is literal.
    pub fn workspace(&self, dir: &str) -> Option<&str> {
        let (root, members) = std::iter::once(dir)
            .chain(enclosing_dirs(dir))
            .find_map(|d| self.workspaces.get_key_value(d))?;
        let dir = if dir == root {
            ""
        } else {
            strip_repo_prefix(dir, root)?
        };
        members
            .iter()
            .any(|member| {
                let (parent, leaf) = manifest_parts(member);
                if !matches!(leaf, "*" | "**") {
                    return member == dir;
                }
                strip_repo_prefix(dir, parent).is_some_and(|tail| {
                    !tail.is_empty()
                        && (leaf == "**" || !tail.contains('/'))
                        && !tail.split('/').any(|part| part.starts_with('.'))
                })
            })
            .then_some(root)
    }

    pub fn classify(&self, path: &str, root: Option<&Path>) -> (Role, &'static str) {
        let mut relative = path;
        let mut std_path = path.starts_with("std/");
        let mut std_batch = false;
        let workspace = nearest_ancestor(&self.workspaces, path);
        if let Some((dir, package)) = nearest_ancestor(&self.packages, path).filter(|(dir, _)| {
            workspace.is_none_or(|(root, _)| root.len() <= dir.len()) && !self.grants_only(dir)
        }) {
            relative = strip_repo_prefix(path, dir).unwrap_or(path);
            let standalone = Some((root.unwrap_or_else(|| Path::new("")), dir));
            let (base, batch_path) = self
                .workspace(dir)
                .and_then(|root| strip_repo_prefix(path, root))
                .map_or((standalone, relative), |path| (None, path));
            std_path = batch_path.starts_with("std/");
            let Some(source_path) = strip_repo_prefix(relative, &package.src) else {
                return (Role::Irrelevant, "");
            };
            if source_path.split('/').any(|part| part.starts_with('.'))
                || package.unloaded.matches(base, batch_path)
            {
                return (Role::Irrelevant, "");
            }
            if let Some(batch) = package.batches.iter().find(|b| {
                b.include.matches(base, batch_path) && !b.exclude.matches(base, batch_path)
            }) {
                let role = if batch.test {
                    Role::Test
                } else {
                    Role::Production
                };
                return (role, if std_path || batch.std { "std" } else { "" });
            }
            if !package.batches.is_empty() {
                return (Role::Irrelevant, "");
            }
            // The inferred production batch takes its package's name.
            std_batch = package.name == "std";
            relative = source_path;
        } else if workspace.is_some() {
            // A workspace discovers sources through packages, not loose example copies.
            return (Role::Irrelevant, "");
        }
        let stem = relative
            .rsplit('/')
            .next()
            .unwrap()
            .rsplit_once('.')
            .map_or("", |p| p.0);
        let test = stem == "tests"
            || stem.ends_with("_tests")
            || stem.ends_with("_test")
            || stem.ends_with("_spec")
            || has_dir_segment(relative, &["tests"]);
        let role = if test { Role::Test } else { Role::Production };
        let default = if std_path || (std_batch && !test) {
            "std"
        } else {
            ""
        };
        (role, default)
    }
}

impl Package {
    fn dependencies(&self, test: bool) -> impl Iterator<Item = &Dependency> {
        self.deps
            .iter()
            .chain(self.test_deps.iter().filter(move |_| test))
    }

    pub fn depends_on(
        &self,
        dir: &str,
        target: &Package,
        test: bool,
        same_workspace: bool,
    ) -> bool {
        self.dependencies(test).any(|dep| match &dep.source {
            DepSource::Path(path) => path == dir,
            DepSource::Workspace => same_workspace && dep.name == target.name,
            DepSource::External => false,
        })
    }

    pub fn external_name(&self, path: &str, test: bool) -> Option<&str> {
        self.dependencies(test)
            .map(|dep| dep.name.as_str())
            .filter(|name| within(path, name))
            .max_by_key(|name| name.len())
    }
}

pub(super) fn within(path: &str, package: &str) -> bool {
    path.strip_prefix(package)
        .is_some_and(|tail| tail.is_empty() || tail.starts_with('.'))
}
