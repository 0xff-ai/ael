//! Authored lines of the `ael.ref` calls, for diagnostics about a reference.
//!
//! An evaluated reference does not record where it was written. The parsed source does, so the
//! compiler matches the two.

use std::ffi::OsStr;
use std::path::{Component, Path};

use ael_model::{EntityKey, EntityKind, SourceLoc};
use kcl_ast::ast::{
    AssignStmt, CallExpr, ConfigEntry, ConfigExpr, ConfigIfEntryExpr, LambdaExpr, NodeRef,
    SchemaExpr, Stmt, UnificationStmt,
};
use kcl_ast::walker::MutSelfWalker;

use crate::edge_args::{config_key, keyword, ref_constructor, string_literal};
use crate::layout::ParsedModule;

/// One call of an `ael.ref` constructor in authored source.
#[derive(Debug)]
pub(crate) struct ReferenceSite {
    /// Called constructor, such as `Component`.
    pub(crate) constructor: String,
    /// Target ID, when written as a string literal.
    pub(crate) target: Option<String>,
    /// Declaration-level field around the call, such as `uses`, `steps`, `transitions`, `sides`,
    /// `sanitizes`, `scope`, or `forbids_per`.
    pub(crate) field: Option<String>,
    /// Line of the outermost schema expression around the call. `None` for a call outside any
    /// declaration, such as in a shared variable or a lambda.
    pub(crate) declaration: Option<u64>,
    /// True when the call occurs inside a lambda expression.
    pub(crate) in_lambda: bool,
    /// True when the call is in `.ael/ext/**/*.k`.
    pub(crate) in_ext: bool,
    /// True when the call is in `.ael/changes/**/*.k`.
    pub(crate) in_change: bool,
    /// True when the call is inside a KCL-private `_`-prefixed top-level binding.
    pub(crate) in_private_binding: bool,
    pub(crate) loc: SourceLoc,
}

impl ReferenceSite {
    /// True when this site is inside the declaration at `declared`.
    pub(crate) fn is_inside(&self, declared: &SourceLoc) -> bool {
        self.loc.file == declared.file && self.declaration == Some(declared.line)
    }

    /// True when this site stands outside every declaration in a module that `declared` can reach
    /// (same file, public `.ael/ext/` binding, or another live file in the same directory).
    pub(crate) fn is_reachable_outside(&self, declared: &SourceLoc) -> bool {
        self.declaration.is_none()
            && (self.loc.file == declared.file
                || (self.in_ext && !self.in_private_binding)
                || (!self.in_ext
                    && !self.in_change
                    && self.loc.file.parent() == declared.file.parent()))
    }

    /// True when this site is a top-level shared variable (outside any lambda) reachable from
    /// `declared`.
    pub(crate) fn is_shared_for(&self, declared: &SourceLoc) -> bool {
        !self.in_lambda && self.is_reachable_outside(declared)
    }
}

/// Every `ael.ref` call of the authored modules.
#[derive(Debug, Default)]
pub(crate) struct ReferenceIndex {
    sites: Vec<ReferenceSite>,
}

impl ReferenceIndex {
    pub(crate) fn from_modules<'a>(
        ael_dir: &Path,
        modules: impl IntoIterator<Item = &'a ParsedModule>,
    ) -> Self {
        let mut sites = Vec::new();
        for parsed in modules {
            let first_dir = parsed
                .path
                .strip_prefix(ael_dir)
                .ok()
                .and_then(|rel| rel.components().next());
            let in_ext = first_dir == Some(Component::Normal(OsStr::new("ext")));
            let in_change = first_dir == Some(Component::Normal(OsStr::new("changes")));
            let mut walker = SiteWalker {
                file: &parsed.path,
                in_ext,
                in_change,
                in_private_binding: false,
                ref_modules: parsed.names_of_import("ael.ref"),
                field: None,
                declaration: None,
                in_lambda: false,
                sites: &mut sites,
            };
            walker.walk_module(&parsed.module);
        }
        Self { sites }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &ReferenceSite> {
        self.sites.iter()
    }

    /// Line of the reference to `target` in `field` of the declaration at `declared`.
    ///
    /// Prefers a call inside the declaration, then one outside any declaration, whose value the
    /// declaration can reach through a variable. A call inside another declaration never matches.
    /// Among equals, the first one from line `from` on wins. A call with a computed ID matches
    /// only inside the declaration and the field, and only if no literal does.
    pub(crate) fn locate(
        &self,
        target: &EntityKey,
        field: &str,
        declared: &SourceLoc,
        from: u64,
    ) -> Option<&SourceLoc> {
        self.locate_in_range(target, field, declared, from, None)
    }

    /// Like [`Self::locate`], restricting matches inside `declared` to lines `from..=until` when
    /// `until` is set (such as one `change.Waiver` within a `change.Change`).
    pub(crate) fn locate_in_range(
        &self,
        target: &EntityKey,
        field: &str,
        declared: &SourceLoc,
        from: u64,
        until: Option<u64>,
    ) -> Option<&SourceLoc> {
        let in_range = |line: u64| line >= from && until.is_none_or(|end| line <= end);
        let is_inside = |site: &ReferenceSite| site.is_inside(declared) && in_range(site.loc.line);
        let field_matches = |site: &ReferenceSite| {
            site.field
                .as_deref()
                .is_none_or(|site_field| site_field == field || site_field.starts_with('_'))
        };
        let of_kind = || {
            self.sites
                .iter()
                .filter(|site| EntityKind::from_schema_name(&site.constructor) == Some(target.kind))
        };
        let literal = of_kind()
            .filter(|site| {
                site.target.as_deref() == Some(target.id.as_str())
                    && ((is_inside(site) && field_matches(site)) || site.is_shared_for(declared))
            })
            .min_by_key(|site| {
                (
                    !is_inside(site),
                    site.field.as_deref() != Some(field),
                    site.loc.file != declared.file,
                    site.loc.line < from,
                    &site.loc,
                )
            });
        let computed = || {
            of_kind()
                .filter(|site| {
                    site.target.is_none() && site.field.as_deref() == Some(field) && is_inside(site)
                })
                .min_by_key(|site| (site.loc.line < from, &site.loc))
        };
        literal.or_else(computed).map(|site| &site.loc)
    }
}

struct SiteWalker<'a> {
    file: &'a Path,
    in_ext: bool,
    in_change: bool,
    in_private_binding: bool,
    /// Names under which the module imports `ael.ref`.
    ref_modules: Vec<String>,
    field: Option<String>,
    declaration: Option<u64>,
    in_lambda: bool,
    sites: &'a mut Vec<ReferenceSite>,
}

impl SiteWalker<'_> {
    fn walk_entries(&mut self, items: &[NodeRef<ConfigEntry>]) {
        for item in items {
            let outer = self.field.clone();
            if let Some(key) = config_key(&item.node)
                && (self.declaration.is_none()
                    || self.field.is_none()
                    || matches!(self.field.as_deref(), Some("binds" | "waivers")))
            {
                self.field = Some(key);
            }
            self.walk_expr(&item.node.value.node);
            self.field = outer;
        }
    }
}

impl MutSelfWalker for SiteWalker<'_> {
    fn walk_module(&mut self, module: &kcl_ast::ast::Module) {
        for stmt in &module.body {
            let is_private = match &stmt.node {
                Stmt::Assign(AssignStmt { targets, .. }) => targets
                    .first()
                    .is_some_and(|t| t.node.get_name().starts_with('_')),
                Stmt::Unification(UnificationStmt { target, .. }) => target
                    .node
                    .names
                    .first()
                    .is_some_and(|n| n.node.starts_with('_')),
                _ => false,
            };
            let outer = std::mem::replace(&mut self.in_private_binding, is_private);
            self.walk_stmt(&stmt.node);
            self.in_private_binding = outer;
        }
    }

    fn walk_schema_expr(&mut self, schema: &SchemaExpr) {
        let outer = self.declaration;
        if outer.is_none() && !self.in_lambda {
            self.declaration = Some(schema.name.line);
        }
        for arg in &schema.args {
            self.walk_expr(&arg.node);
        }
        for keyword in &schema.kwargs {
            self.walk_keyword(&keyword.node);
        }
        self.walk_expr(&schema.config.node);
        self.declaration = outer;
    }

    fn walk_lambda_expr(&mut self, lambda: &LambdaExpr) {
        let outer = std::mem::replace(&mut self.in_lambda, true);
        if let Some(arguments) = &lambda.args {
            self.walk_arguments(&arguments.node);
        }
        for stmt in &lambda.body {
            self.walk_stmt(&stmt.node);
        }
        self.in_lambda = outer;
    }

    fn walk_config_expr(&mut self, config: &ConfigExpr) {
        self.walk_entries(&config.items);
    }

    fn walk_config_if_entry_expr(&mut self, config: &ConfigIfEntryExpr) {
        self.walk_expr(&config.if_cond.node);
        self.walk_entries(&config.items);
        if let Some(orelse) = &config.orelse {
            self.walk_expr(&orelse.node);
        }
    }

    fn walk_call_expr(&mut self, call: &CallExpr) {
        let constructor = ref_constructor(call, &self.ref_modules);
        if let Some(constructor) = constructor {
            let target = call.args.first().or_else(|| keyword(call, "id"));
            self.sites.push(ReferenceSite {
                constructor: constructor.to_owned(),
                target: target.and_then(|expr| string_literal(&expr.node)),
                field: self.field.clone(),
                declaration: self.declaration,
                in_lambda: self.in_lambda,
                in_ext: self.in_ext,
                in_change: self.in_change,
                in_private_binding: self.in_private_binding,
                loc: SourceLoc {
                    file: self.file.to_path_buf(),
                    line: target.map_or(call.func.line, |expr| expr.line),
                },
            });
        }
        let is_forbid_holder = matches!(constructor, Some("Component" | "Extern"));
        self.walk_expr(&call.func.node);
        for (index, arg) in call.args.iter().enumerate() {
            if is_forbid_holder && index == 2 {
                let outer = self.field.replace("forbids_per".to_owned());
                self.walk_expr(&arg.node);
                self.field = outer;
            } else {
                self.walk_expr(&arg.node);
            }
        }
        for kw in &call.keywords {
            if is_forbid_holder && kw.node.arg.node.get_name() == "per" {
                let outer = self.field.replace("forbids_per".to_owned());
                self.walk_keyword(&kw.node);
                self.field = outer;
            } else {
                self.walk_keyword(&kw.node);
            }
        }
    }
}
