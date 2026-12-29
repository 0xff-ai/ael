//! Authored lines of the `ael.ref` calls, for diagnostics about a reference.
//!
//! An evaluated reference does not record where it was written. The parsed source does, so the
//! compiler matches the two.

use std::path::Path;

use ael_model::{EntityKey, EntityKind, SourceLoc};
use kcl_ast::ast::{
    CallExpr, ConfigEntry, ConfigExpr, ConfigIfEntryExpr, LambdaExpr, NodeRef, SchemaExpr,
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
    /// Innermost field around the call, such as `uses`.
    pub(crate) field: Option<String>,
    /// Line of the outermost schema expression around the call. `None` for a call outside any
    /// declaration, such as in a shared variable or a lambda.
    declaration: Option<u64>,
    pub(crate) loc: SourceLoc,
}

/// Every `ael.ref` call of the authored modules.
#[derive(Debug, Default)]
pub(crate) struct ReferenceIndex {
    sites: Vec<ReferenceSite>,
}

impl ReferenceIndex {
    pub(crate) fn from_modules<'a>(modules: impl IntoIterator<Item = &'a ParsedModule>) -> Self {
        let mut sites = Vec::new();
        for parsed in modules {
            let mut walker = SiteWalker {
                file: &parsed.path,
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
        let is_inside = |site: &ReferenceSite| {
            site.loc.file == declared.file && site.declaration == Some(declared.line)
        };
        let of_kind = || {
            self.sites
                .iter()
                .filter(|site| EntityKind::from_schema_name(&site.constructor) == Some(target.kind))
        };
        let literal = of_kind()
            .filter(|site| {
                site.target.as_deref() == Some(target.id.as_str())
                    && (site.declaration.is_none() || is_inside(site))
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
            if let Some(key) = config_key(&item.node) {
                self.field = Some(key);
            }
            self.walk_expr(&item.node.value.node);
            self.field = outer;
        }
    }
}

impl MutSelfWalker for SiteWalker<'_> {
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
        if let Some(constructor) = ref_constructor(call, &self.ref_modules) {
            let target = call.args.first().or_else(|| keyword(call, "id"));
            self.sites.push(ReferenceSite {
                constructor: constructor.to_owned(),
                target: target.and_then(|expr| string_literal(&expr.node)),
                field: self.field.clone(),
                declaration: self.declaration,
                loc: SourceLoc {
                    file: self.file.to_path_buf(),
                    line: target.map_or(call.func.line, |expr| expr.line),
                },
            });
        }
        self.walk_expr(&call.func.node);
        for arg in &call.args {
            self.walk_expr(&arg.node);
        }
        for keyword in &call.keywords {
            self.walk_keyword(&keyword.node);
        }
    }
}
