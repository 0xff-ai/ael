//! Subsystem import isolation checker enforcing [`Rule::SpecImportIsolation`].

use std::collections::BTreeSet;
use std::path::{Component, Path};

use ael_model::{Diagnostic, Rule, SourceLoc};
use kcl_ast::ast::Stmt;
use kcl_sema::builtin::STANDARD_SYSTEM_MODULES;

use crate::layout::{ParsedModule, WorkspaceLayout};

/// Pure, deterministic, zero-I/O KCL standard library packages permitted in any `.ael/` file.
const KCL_STDLIB_PACKAGES: &[&str] = &["base64", "math", "regex", "units"];

/// KCL resolves a built-in package before a directory or dependency of the same name, and most of
/// them read the clock, files, network or runtime.
fn is_ambient_package(root_package: &str) -> bool {
    STANDARD_SYSTEM_MODULES.contains(&root_package) && !KCL_STDLIB_PACKAGES.contains(&root_package)
}

/// Typed wrapper around a raw KCL import path (e.g. `ael`, `ael.ref`, `ael.impl`, `packs.security`, `ext`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KclImportPath<'a>(&'a str);

impl<'a> KclImportPath<'a> {
    /// Wrap a raw KCL import path string.
    #[must_use]
    pub(crate) const fn new(raw: &'a str) -> Self {
        Self(raw)
    }

    /// Raw import string.
    #[must_use]
    pub(crate) const fn as_str(&self) -> &'a str {
        self.0
    }

    /// Return `true` if this is a relative import starting with `.`.
    #[must_use]
    pub(crate) fn is_relative(&self) -> bool {
        self.0.starts_with('.')
    }

    /// Top-level external package segment when this is a non-relative import.
    #[must_use]
    pub(crate) fn root_package(&self) -> Option<&'a str> {
        if self.is_relative() {
            return None;
        }
        self.0.split('.').next().filter(|s| !s.is_empty())
    }

    /// Return `true` if this import targets a KCL stdlib package or declared `kcl.mod` dependency.
    #[must_use]
    pub(crate) fn is_allowed_external(&self, declared_deps: &BTreeSet<String>) -> bool {
        let Some(root_pkg) = self.root_package() else {
            return false;
        };
        !is_ambient_package(root_pkg) && declared_deps.contains(root_pkg)
            || KCL_STDLIB_PACKAGES.contains(&root_pkg)
    }

    /// Resolve an internal KCL import path relative to `file_dir` into `.ael/`-rooted segments.
    ///
    /// Returns `None` when a relative import walks above `.ael/` (e.g. `..ext` from `.ael/` root).
    #[must_use]
    pub(crate) fn resolve_internal(&self, file_dir: &[String]) -> Option<Vec<String>> {
        let leading_dots = self.0.bytes().take_while(|&b| b == b'.').count();
        let remainder = &self.0[leading_dots..];
        let mut resolved = if leading_dots == 0 {
            Vec::new()
        } else {
            let up = leading_dots - 1;
            let keep = file_dir.len().checked_sub(up)?;
            file_dir[..keep].to_vec()
        };
        for seg in remainder.split('.').filter(|s| !s.is_empty()) {
            resolved.push(seg.to_owned());
        }
        Some(resolved)
    }
}

/// Typed reason an internal KCL import violates `spec/import-isolation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::Display)]
pub(crate) enum IsolationViolation {
    #[strum(
        serialize = "KCL built-in packages outside the allowlist make evaluation nondeterministic"
    )]
    AmbientPackage,
    #[strum(serialize = "relative import escapes the `.ael/` workspace root")]
    EscapesWorkspace,
    #[strum(serialize = "live files cannot import from `changes/`")]
    ImportsChanges,
    #[strum(serialize = "subsystem files cannot import sibling subsystem files")]
    SiblingSubsystemFile,
    #[strum(serialize = "subsystem directories cannot import sibling directories")]
    SiblingDirectory,
    #[strum(serialize = "root live files cannot import subsystem directories directly")]
    RootImportsSubsystem,
}

impl WorkspaceLayout {
    /// Inspect every parsed module and append [`Rule::SpecImportIsolation`] diagnostics
    /// for any disallowed import statement.
    pub(crate) fn check_import_isolation(
        &self,
        modules: &[ParsedModule],
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let declared_deps = self.manifest.declared_dep_names();
        for parsed in modules {
            let rel = parsed
                .path
                .strip_prefix(&self.ael_dir)
                .unwrap_or(&parsed.path);
            let file_dir: Vec<String> = rel
                .parent()
                .into_iter()
                .flat_map(Path::components)
                .filter_map(|c| match c {
                    Component::Normal(s) => s.to_str().map(str::to_owned),
                    _ => None,
                })
                .collect();
            let file_stem = rel.file_stem().and_then(|s| s.to_str()).unwrap_or_default();

            for stmt in &parsed.module.body {
                let Stmt::Import(import_stmt) = &stmt.node else {
                    continue;
                };
                let import_path = KclImportPath::new(import_stmt.path.node.as_str());
                if import_path.is_allowed_external(&declared_deps) {
                    continue;
                }

                let ambient = import_path.root_package().is_some_and(is_ambient_package);
                let violation = match import_path.resolve_internal(&file_dir) {
                    _ if ambient => Some(IsolationViolation::AmbientPackage),
                    None => Some(IsolationViolation::EscapesWorkspace),
                    Some(resolved) => check_import_target(&file_dir, file_stem, &resolved),
                };
                if let Some(violation) = violation {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::SpecImportIsolation,
                            format!(
                                "`{}` imports `{}`: {violation} (use `import ael.ref` typed handles instead)",
                                rel.display(),
                                import_path.as_str()
                            ),
                        )
                        .with_loc(Some(SourceLoc {
                            file: parsed.path.clone(),
                            line: stmt.line,
                        })),
                    );
                }
            }
        }
    }
}

/// Validate a resolved internal import path against subsystem isolation rules.
#[must_use]
pub fn check_import_target(
    file_dir: &[String],
    file_stem: &str,
    resolved: &[String],
) -> Option<IsolationViolation> {
    let first = resolved.first().map(String::as_str);
    if first == Some("changes") {
        return Some(IsolationViolation::ImportsChanges);
    }
    if first == Some("ext") {
        return None;
    }

    // Files inside a flat `subsystems/<name>.k` layout cannot import sibling subsystem files.
    if file_dir.len() == 1 && file_dir[0] == "subsystems" {
        if first == Some("subsystems") {
            let target = resolved.get(1).map(String::as_str);
            if target != Some(file_stem) && target != Some("ext") {
                return Some(IsolationViolation::SiblingSubsystemFile);
            }
            return None;
        }
        return Some(IsolationViolation::SiblingDirectory);
    }

    // Files inside any nested subsystem/system directory cannot import a different directory.
    if !file_dir.is_empty() && !resolved.starts_with(file_dir) {
        return Some(IsolationViolation::SiblingDirectory);
    }

    // Root `.ael/` files may only import `ext` (or same-package symbols without imports).
    if file_dir.is_empty() && !resolved.is_empty() {
        return Some(IsolationViolation::RootImportsSubsystem);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_internal_rejects_out_of_bounds_relative_imports() {
        assert_eq!(KclImportPath::new("..ext").resolve_internal(&[]), None);
        assert_eq!(
            KclImportPath::new("...ext").resolve_internal(&["sub".to_string()]),
            None
        );
        assert_eq!(
            KclImportPath::new("..ext").resolve_internal(&["sub".to_string()]),
            Some(vec!["ext".to_string()])
        );
    }

    #[test]
    fn stdlib_allowlist_only_permits_pure_deterministic_packages() {
        let declared = BTreeSet::from(["ael".to_owned()]);
        for allowed in ["base64", "math", "regex", "units"] {
            assert!(
                KCL_STDLIB_PACKAGES.contains(&allowed),
                "expected pure stdlib `{allowed}` to be permitted"
            );
            assert!(KclImportPath::new(allowed).is_allowed_external(&declared));
        }
        for forbidden in [
            "crypto",
            "datetime",
            "file",
            "json",
            "manifests",
            "net",
            "template",
            "yaml",
        ] {
            assert!(
                !KCL_STDLIB_PACKAGES.contains(&forbidden),
                "expected impure/IO stdlib `{forbidden}` to be excluded"
            );
            assert!(!KclImportPath::new(forbidden).is_allowed_external(&declared));
        }
    }
}
