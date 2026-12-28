//! Agreement of `ref.Component` and `ref.Extern` with the schema that declares their target.
//!
//! Both declare entities of kind `component`, so the graph cannot tell the two references apart.
//! `ExternRef` carries the field `external` for this check, which removes it before the values are
//! decoded. A reference with a literal ID is checked in the parsed source, at its own line. The
//! evaluated values cover the rest, such as an ID passed to a helper.

use std::collections::BTreeMap;
use std::path::Path;

use ael_model::{Diagnostic, EntityKind, Rule, SourceLoc};
use kcl_ast::ast::{
    CallExpr, ConfigEntry, ConfigExpr, ConfigIfEntryExpr, Expr, NodeRef, SchemaExpr,
};
use kcl_ast::walker::MutSelfWalker;
use serde_json::Value;

use crate::discovery::SchemaHierarchy;
use crate::edge_args::{
    Declaration, builder_receiver, config_key, keyword, ref_constructor, string_literal,
};
use crate::layout::ParsedModule;

/// Field of an `ExternRef` that a `ComponentRef` lacks. Never part of the compiled graph.
const MARKER: &str = "external";

/// Entity fields that hold a `ComponentRef` and accept no `ExternRef`.
const OWNED_FIELDS: [&str; 2] = ["parent", OWNER_FIELD];

/// Entity field that holds the first argument of `ael.Operation` and `ael.State`.
const OWNER_FIELD: &str = "component";

/// Schema that declares an entity of kind `component`, and the `ref` constructor of the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DependencySchema {
    Component,
    Extern,
}

impl DependencySchema {
    const fn of(external: bool) -> Self {
        if external {
            Self::Extern
        } else {
            Self::Component
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Component => "Component",
            Self::Extern => "Extern",
        }
    }

    fn from_constructor(name: &str) -> Option<Self> {
        [Self::Component, Self::Extern]
            .into_iter()
            .find(|schema| schema.name() == name)
    }
}

/// Schema that built an evaluated reference of kind `component`.
pub(crate) fn reference_schema(reference: &serde_json::Map<String, Value>) -> DependencySchema {
    DependencySchema::of(reference.contains_key(MARKER))
}

/// Schema that declares each component, by ID, from evaluated entities whose `external` is set.
pub(crate) fn declared_schemas(entities: &[Value]) -> BTreeMap<String, DependencySchema> {
    entities
        .iter()
        .filter(|entity| is_component(entity))
        .filter_map(|entity| {
            let id = entity.get("id")?.as_str()?.to_owned();
            let external = entity.get("external")?.as_bool()?;
            Some((id, DependencySchema::of(external)))
        })
        .collect()
}

fn is_component(value: &Value) -> bool {
    value.get("kind").and_then(Value::as_str) == Some(EntityKind::Component.as_str())
}

/// One call of `ref.Component` or `ref.Extern` in authored source.
#[derive(Debug)]
struct ReferenceSite {
    schema: DependencySchema,
    /// Target ID, when written as a string literal.
    target: Option<String>,
    /// Innermost field around the call, such as `uses`.
    field: Option<String>,
    /// The call is the receiver of `.operation()` or `.state()`.
    is_receiver: bool,
    loc: SourceLoc,
}

/// Component references of the authored modules, and the schema that declares each target.
#[derive(Debug)]
pub(crate) struct ExternRefIndex {
    sites: Vec<ReferenceSite>,
    declared: BTreeMap<String, DependencySchema>,
}

impl ExternRefIndex {
    pub(crate) fn from_modules<'a>(
        modules: impl IntoIterator<Item = &'a ParsedModule>,
        hierarchy: &SchemaHierarchy,
        declared: BTreeMap<String, DependencySchema>,
    ) -> Self {
        let mut sites = Vec::new();
        for parsed in modules {
            let mut walker = SiteWalker {
                file: &parsed.path,
                ref_modules: parsed.names_of_import("ael.ref"),
                hierarchy,
                field: None,
                is_receiver: false,
                sites: &mut sites,
            };
            walker.walk_module(&parsed.module);
        }
        Self { sites, declared }
    }

    /// Report every reference with a literal ID whose constructor differs from the declaration.
    pub(crate) fn literal_mismatches(&self) -> impl Iterator<Item = Diagnostic> {
        self.sites.iter().filter_map(|site| {
            let target = site.target.as_deref()?;
            let declared = self.mismatch(target, site.schema)?;
            let message =
                mismatch_message(target, declared, site.field.as_deref(), site.is_receiver);
            Some(Diagnostic::new(Rule::SpecSchema, message).with_loc(Some(site.loc.clone())))
        })
    }

    /// Report references in one evaluated declaration that differ from the declaration of their
    /// target and that [`Self::literal_mismatches`] does not cover. Removes the marker of every
    /// `ExternRef`, so the declaration decodes.
    pub(crate) fn check(
        &self,
        value: &mut Value,
        declaration: &Declaration<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        if let Value::Object(fields) = value {
            for (field, value) in fields {
                self.check_field(value, field, declaration, diagnostics);
            }
        }
    }

    fn check_field(
        &self,
        value: &mut Value,
        field: &str,
        declaration: &Declaration<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let is_reference = is_component(value);
        match value {
            Value::Object(map) => {
                if is_reference {
                    let schema = reference_schema(map);
                    map.remove(MARKER);
                    if let Some(target) = map.get("id").and_then(Value::as_str)
                        && let Some(declared) = self.mismatch(target, schema)
                        && !self.has_literal_site(target, schema)
                    {
                        let loc = self
                            .locate_computed(schema, field, declaration.loc)
                            .unwrap_or(declaration.loc);
                        let message = mismatch_message(target, declared, Some(field), false);
                        let mut diagnostic =
                            Diagnostic::new(Rule::SpecSchema, message).with_loc(Some(loc.clone()));
                        if let Some(key) = declaration.entity {
                            diagnostic = diagnostic.with_entity(key.clone());
                        }
                        diagnostics.push(diagnostic);
                    }
                }
                for nested in map.values_mut() {
                    self.check_field(nested, field, declaration, diagnostics);
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.check_field(item, field, declaration, diagnostics);
                }
            }
            _ => {}
        }
    }

    /// Schema that declares `target`, when it is not the one that `reference` names. `None` for an
    /// undeclared target, which the graph reports as unresolved.
    fn mismatch(&self, target: &str, reference: DependencySchema) -> Option<DependencySchema> {
        self.declared
            .get(target)
            .copied()
            .filter(|declared| *declared != reference)
    }

    fn has_literal_site(&self, target: &str, schema: DependencySchema) -> bool {
        self.sites
            .iter()
            .any(|site| site.schema == schema && site.target.as_deref() == Some(target))
    }

    /// Closest call with a computed ID: in the same field, then in the same file, then on the
    /// nearest line after the declaration.
    fn locate_computed(
        &self,
        schema: DependencySchema,
        field: &str,
        declared: &SourceLoc,
    ) -> Option<&SourceLoc> {
        self.sites
            .iter()
            .filter(|site| site.schema == schema && site.target.is_none())
            .min_by_key(|site| {
                (
                    site.field.as_deref() != Some(field),
                    site.loc.file != declared.file,
                    site.loc.line < declared.line,
                    &site.loc,
                )
            })
            .map(|site| &site.loc)
    }
}

/// Names the schema that declares `target`, and the reference to write, unless the position accepts
/// only a `Component`.
fn mismatch_message(
    target: &str,
    declared: DependencySchema,
    field: Option<&str>,
    is_receiver: bool,
) -> String {
    let name = declared.name();
    let cause = format!("`{target}` is declared with `ael.{name}`");
    if declared == DependencySchema::Extern {
        if is_receiver || field == Some(OWNER_FIELD) {
            return format!("{cause}: only an `ael.Component` has operations and states");
        }
        if let Some(field) = field.filter(|field| OWNED_FIELDS.contains(field)) {
            return format!("{cause}: `{field}` accepts only an `ael.Component`");
        }
    }
    format!("{cause}: write `ref.{name}(\"{target}\")`")
}

struct SiteWalker<'a> {
    file: &'a Path,
    /// Names under which the module imports `ael.ref`.
    ref_modules: Vec<String>,
    hierarchy: &'a SchemaHierarchy,
    field: Option<String>,
    is_receiver: bool,
    sites: &'a mut Vec<ReferenceSite>,
}

impl SiteWalker<'_> {
    fn walk_in_field(&mut self, field: Option<String>, expr: &Expr) {
        let outer = self.field.clone();
        if field.is_some() {
            self.field = field;
        }
        self.walk_expr(expr);
        self.field = outer;
    }

    fn walk_entries(&mut self, items: &[NodeRef<ConfigEntry>]) {
        for item in items {
            self.walk_in_field(config_key(&item.node), &item.node.value.node);
        }
    }
}

impl MutSelfWalker for SiteWalker<'_> {
    fn walk_schema_expr(&mut self, schema: &SchemaExpr) {
        let owned = matches!(
            self.hierarchy.resolve(&schema.name.node.get_name()),
            Some(EntityKind::Operation | EntityKind::State)
        );
        for (index, arg) in schema.args.iter().enumerate() {
            let field = (owned && index == 0).then(|| OWNER_FIELD.to_owned());
            self.walk_in_field(field, &arg.node);
        }
        for kwarg in &schema.kwargs {
            let field =
                (owned && kwarg.node.arg.node.get_name() == "comp").then(|| OWNER_FIELD.to_owned());
            if let Some(value) = &kwarg.node.value {
                self.walk_in_field(field, &value.node);
            }
        }
        self.walk_expr(&schema.config.node);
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
        let is_receiver = std::mem::take(&mut self.is_receiver);
        if let Some(schema) =
            ref_constructor(call, &self.ref_modules).and_then(DependencySchema::from_constructor)
        {
            let target = call.args.first().or_else(|| keyword(call, "slug"));
            self.sites.push(ReferenceSite {
                schema,
                target: target.and_then(|expr| string_literal(&expr.node)),
                field: self.field.clone(),
                is_receiver,
                loc: SourceLoc {
                    file: self.file.to_path_buf(),
                    line: target.map_or(call.func.line, |expr| expr.line),
                },
            });
        }
        self.is_receiver = builder_receiver(call).is_some();
        self.walk_expr(&call.func.node);
        self.is_receiver = false;
        for arg in &call.args {
            self.walk_expr(&arg.node);
        }
        for keyword in &call.keywords {
            self.walk_keyword(&keyword.node);
        }
    }
}
