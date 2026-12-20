//! Virtual-filesystem-backed TypeScript/JavaScript workspace & `tsconfig` resolver powered by
//! [`oxc_resolver`].
//!
//! Resolves workspace package names (from `pnpm-workspace.yaml` and root `package.json#workspaces`),
//! `package.json` `exports`/`imports`/`main`/`module`, and `tsconfig.json`/`jsconfig.json` `paths`
//! entirely in memory against [`ael_ast::SymbolIndex`]—so live checkouts and historical
//! revisions behave identically without requiring `node_modules`.

use ael_project_npm::{NpmData, NpmPackageRef, TYPE_FIELDS, VALUE_FIELDS};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxc_resolver::{
    FileMetadata, FileSystem, ResolveError, ResolveOptions, ResolverGeneric, TsconfigDiscovery,
};

const VIRTUAL_ROOT: &str = "/ael-root";

#[derive(Debug, Default)]
struct AelVirtualFs {
    /// Repo-relative file path -> optional raw text (present for manifests & tsconfigs).
    files: BTreeMap<String, Option<Arc<str>>>,
    /// Repo-relative directory paths ("" represents VIRTUAL_ROOT).
    dirs: BTreeSet<String>,
    /// Virtual symlink path (`node_modules/<pkg>`) -> target repo-relative package dir.
    workspace_links: BTreeMap<String, String>,
    /// Virtual directories synthesized for `node_modules` and `@scope` folders.
    virtual_dirs: BTreeSet<String>,
}

impl AelVirtualFs {
    fn build<'a>(indexed_files: impl Iterator<Item = &'a str>, npm: &NpmData) -> Self {
        let mut fs = Self::default();
        fs.dirs.insert(String::new());

        for file in indexed_files {
            fs.insert_file(file, None);
        }
        for (dir, manifest) in &npm.ts_package_manifests {
            let path = ael_ast::project_model::manifest_path(dir, "package.json");
            fs.insert_file(&path, Some(Arc::from(manifest.raw_json.as_str())));
        }
        for (path, content) in &npm.ts_configs {
            fs.insert_file(path, Some(Arc::from(content.as_str())));
        }

        for (pkg_name, dirs) in &npm.packages {
            let [dir] = dirs.as_slice() else { continue };
            let link_rel = format!("node_modules/{pkg_name}");
            fs.virtual_dirs.insert("node_modules".to_owned());
            if let Some((scope, _)) = pkg_name.split_once('/') {
                fs.virtual_dirs.insert(format!("node_modules/{scope}"));
            }
            fs.workspace_links.insert(link_rel, dir.clone());
        }

        fs
    }

    fn insert_file(&mut self, rel: &str, content: Option<Arc<str>>) {
        self.files.insert(rel.to_owned(), content);
        for parent in ael_ast::paths::enclosing_dirs(rel) {
            if !self.dirs.insert(parent.into()) {
                break;
            }
        }
    }

    fn strip_root(path: &Path) -> Option<String> {
        ael_ast::normalize_rel_path("", path.strip_prefix(VIRTUAL_ROOT).ok()?.to_str()?)
    }

    fn resolve_symlink_rel(&self, rel: &str) -> String {
        let Some(pkg_rest) = rel.strip_prefix("node_modules/") else {
            return rel.to_owned();
        };
        let NpmPackageRef {
            name: pkg,
            subpath: tail,
        } = NpmPackageRef::parse(pkg_rest);
        let link_key = format!("node_modules/{pkg}");
        let Some(target) = self.workspace_links.get(&link_key) else {
            return rel.to_owned();
        };
        match tail {
            Some(rest) if !target.is_empty() => format!("{target}/{rest}"),
            Some(rest) => rest.to_owned(),
            None => target.clone(),
        }
    }
}

#[derive(Clone, Default)]
struct SharedVirtualFs(Arc<AelVirtualFs>);

fn relative(path: &Path) -> io::Result<String> {
    AelVirtualFs::strip_root(path).ok_or(io::ErrorKind::NotFound.into())
}

impl FileSystem for SharedVirtualFs {
    fn new() -> Self {
        Self::default()
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.read_to_string(path).map(String::into_bytes)
    }

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        let rel = relative(path)?;
        let resolved = self.0.resolve_symlink_rel(&rel);
        match self.0.files.get(&resolved) {
            Some(Some(content)) => Ok(content.to_string()),
            Some(None) => Ok(String::new()),
            None => Err(io::Error::from(io::ErrorKind::NotFound)),
        }
    }

    fn metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        let rel = relative(path)?;
        let resolved = self.0.resolve_symlink_rel(&rel);
        if self.0.files.contains_key(&resolved) {
            Ok(FileMetadata::new(true, false, false))
        } else if self.0.dirs.contains(&resolved) || self.0.virtual_dirs.contains(&resolved) {
            Ok(FileMetadata::new(false, true, false))
        } else {
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
    }

    fn symlink_metadata(&self, path: &Path) -> io::Result<FileMetadata> {
        let rel = relative(path)?;
        if self.0.workspace_links.contains_key(&rel) {
            return Ok(FileMetadata::new(false, false, true));
        }
        if self.0.virtual_dirs.contains(&rel) {
            return Ok(FileMetadata::new(false, true, false));
        }
        self.metadata(path)
    }

    fn read_link(&self, path: &Path) -> Result<PathBuf, ResolveError> {
        let rel = relative(path)?;
        let target = self
            .0
            .workspace_links
            .get(&rel)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(Path::new(VIRTUAL_ROOT).join(target))
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.metadata(path)?;
        let rel = relative(path)?;
        Ok(Path::new(VIRTUAL_ROOT).join(self.0.resolve_symlink_rel(&rel)))
    }
}

/// Cached `oxc_resolver` pair (value vs type-only) over the current [`ael_ast::SymbolIndex`].
pub(super) struct TsWorkspaceResolver {
    value: ResolverGeneric<SharedVirtualFs>,
    type_only: ResolverGeneric<SharedVirtualFs>,
}

impl TsWorkspaceResolver {
    pub(super) fn from_parts<'a>(
        indexed_files: impl Iterator<Item = &'a str>,
        npm: &NpmData,
    ) -> Self {
        let vfs = SharedVirtualFs(Arc::new(AelVirtualFs::build(indexed_files, npm)));
        let value = ResolverGeneric::new_with_file_system(vfs.clone(), resolve_options(false));
        let type_only = ResolverGeneric::new_with_file_system(vfs, resolve_options(true));
        Self { value, type_only }
    }

    pub(super) fn resolve(
        &self,
        from_file: &str,
        specifier: &str,
        type_only: bool,
    ) -> Result<Option<String>, ()> {
        let from_abs = PathBuf::from(format!("{VIRTUAL_ROOT}/{from_file}"));
        let resolver = if type_only {
            &self.type_only
        } else {
            &self.value
        };
        if resolver
            .find_tsconfig(&from_abs)
            .map_err(|_| ())?
            .is_some_and(|config| !config.diagnostics().is_empty())
        {
            return Err(());
        }
        match resolver.resolve_file(&from_abs, specifier) {
            Ok(resolution) => {
                Ok(AelVirtualFs::strip_root(resolution.path()).filter(|p| p != from_file))
            }
            Err(
                ResolveError::Json(_)
                | ResolveError::TsconfigNotFound(_)
                | ResolveError::TsconfigSelfReference(_)
                | ResolveError::TsconfigCircularExtend(_)
                | ResolveError::TsconfigLoadFailed { .. },
            ) => Err(()),
            Err(_) => Ok(None),
        }
    }
}

fn to_strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn resolve_options(type_only: bool) -> ResolveOptions {
    let scripts = [".js", ".jsx", ".mjs", ".cjs"];
    let declarations = super::TS_DECLARATION_SUFFIXES;
    let mut extensions = to_strings(&[".ts", ".tsx", ".mts", ".cts"]);
    let order = if type_only {
        [declarations, &scripts]
    } else {
        [&scripts, declarations]
    };
    extensions.extend(order.into_iter().flat_map(to_strings));
    let extension_alias = scripts
        .into_iter()
        .map(|ext| (ext.to_owned(), super::ts_request_candidates(ext, type_only)))
        .collect();
    // Conditional exports follow manifest key order. Enabling "types" even last
    // would let a declaration file shadow the runtime target of a value import.
    let mut condition_names = to_strings(&[
        "source",
        "development",
        "import",
        "require",
        "node",
        "browser",
        "default",
    ]);
    if type_only {
        condition_names.push("types".into());
    }
    ResolveOptions {
        tsconfig: Some(TsconfigDiscovery::Auto),
        extensions,
        extension_alias,
        condition_names,
        main_fields: to_strings(if type_only { TYPE_FIELDS } else { VALUE_FIELDS }),
        node_path: false,
        symlinks: true,
        ..ResolveOptions::default()
    }
}
