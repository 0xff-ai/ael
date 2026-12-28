//! Placement of the arguments of `ref.Component(...)`, `ref.Extern(...)` and `ref.Interface(...)` that
//! describe an edge.
//!
//! `per` and `reason` belong to a `Component.forbids` entry and `purpose` to a `Component.uses`
//! entry, but the schema records them on `ComponentRef`, `ExternRef` and `InterfaceRef`, which many fields accept.
//! KCL cannot restrict an argument to one field, and it locates a `check` inside a reference
//! constructor in the generated schema instead of the caller. So the
//! compiler checks the evaluated values, which see through helpers and variables, and takes the
//! line from the parsed source.

use std::path::Path;

use ael_model::{Diagnostic, EntityKey, EntityKind, Rule, SourceLoc};
use kcl_ast::ast::{CallExpr, ConfigEntry, ConfigExpr, ConfigIfEntryExpr, Expr, NodeRef};
use kcl_ast::walker::MutSelfWalker;
use serde_json::{Map, Value};

use crate::extern_refs::reference_schema;
use crate::layout::ParsedModule;

/// Argument of a reference constructor that is valid only on the references of one `Component` field.
#[derive(Debug)]
struct EdgeArgument {
    name: &'static str,
    /// Each `ref` constructor that takes the argument, with its zero-based position in that
    /// signature (`schema/ael/ref/ref.k`).
    positions: &'static [(&'static str, usize)],
    /// `Component` field whose references accept the argument.
    field: &'static str,
}

static EDGE_ARGUMENTS: [EdgeArgument; 3] = [
    EdgeArgument {
        name: "reason",
        positions: &[("Component", 1), ("Extern", 1)],
        field: "forbids",
    },
    EdgeArgument {
        name: "per",
        positions: &[("Component", 2), ("Extern", 2)],
        field: "forbids",
    },
    EdgeArgument {
        name: "purpose",
        positions: &[("Component", 3), ("Extern", 3), ("Interface", 1)],
        field: "uses",
    },
];

/// `ref` constructor of an evaluated reference that can carry edge arguments. `None` for any other
/// value.
fn edge_constructor(value: &Map<String, Value>) -> Option<&'static str> {
    let kind = value.get("kind")?.as_str()?;
    if kind == EntityKind::Component.as_str() {
        Some(reference_schema(value).name())
    } else if kind == EntityKind::Interface.as_str() {
        Some(EntityKind::Interface.schema_name())
    } else {
        None
    }
}

/// One edge argument passed to a reference constructor in authored source.
#[derive(Debug)]
struct ArgumentSite {
    argument: &'static EdgeArgument,
    /// `ref` constructor that takes the argument, such as `Component`.
    constructor: &'static str,
    /// Target id and argument value, when written as string literals.
    target: Option<String>,
    text: Option<String>,
    /// Innermost config key around the call, such as `uses`.
    field: Option<String>,
    /// `operation` or `state` when the call is only the receiver of that builder.
    builder: Option<String>,
    loc: SourceLoc,
}

/// Edge arguments passed to reference constructors across the authored modules.
#[derive(Debug, Default)]
pub(crate) struct EdgeArgumentIndex {
    sites: Vec<ArgumentSite>,
}

/// Evaluated declaration that holds references.
pub(crate) struct Declaration<'a> {
    /// Name shown in diagnostics, such as `component.core` or `impl.Bind`.
    pub(crate) label: String,
    /// Set for entities, whose fields can accept edge arguments.
    pub(crate) entity: Option<&'a EntityKey>,
    /// Location of the declaration, or the closest one known.
    pub(crate) loc: &'a SourceLoc,
}

impl EdgeArgumentIndex {
    pub(crate) fn from_modules<'a>(modules: impl IntoIterator<Item = &'a ParsedModule>) -> Self {
        let mut sites = Vec::new();
        for parsed in modules {
            let mut walker = SiteWalker {
                file: &parsed.path,
                ref_modules: parsed.names_of_import("ael.ref"),
                field: None,
                builder: None,
                sites: &mut sites,
            };
            walker.walk_module(&parsed.module);
        }
        Self { sites }
    }

    /// Report arguments that `.operation()` or `.state()` drops. Evaluation cannot show them.
    pub(crate) fn dropped_by_builders(&self) -> impl Iterator<Item = Diagnostic> {
        self.sites.iter().filter_map(|site| {
            let builder = site.builder.as_deref()?;
            Some(
                Diagnostic::new(
                    Rule::SpecSchema,
                    format!(
                        "`{}` describes a component reference in `Component.{}`; `.{builder}()` does not carry it over",
                        site.argument.name, site.argument.field,
                    ),
                )
                .with_loc(Some(site.loc.clone())),
            )
        })
    }

    /// Report misplaced and blank edge arguments in one evaluated declaration, and remove them so
    /// that the rest of the declaration still decodes.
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
        match value {
            Value::Object(map) => {
                if let Some(constructor) = edge_constructor(map) {
                    self.check_reference(map, constructor, field, declaration, diagnostics);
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

    fn check_reference(
        &self,
        reference: &mut Map<String, Value>,
        constructor: &'static str,
        field: &str,
        declaration: &Declaration<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        let Some(target) = reference
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return;
        };
        for argument in &EDGE_ARGUMENTS {
            let Some(value) = reference.get(argument.name).filter(|v| !v.is_null()) else {
                continue;
            };
            let text = value.as_str();
            let accepted = field == argument.field
                && declaration
                    .entity
                    .is_some_and(|key| key.kind == EntityKind::Component);
            let message = if !accepted {
                format!(
                    "`{}` on `ref.{constructor}(\"{target}\")` is valid only in `Component.{}`, not in `{field}` of {}",
                    argument.name, argument.field, declaration.label
                )
            } else if text.is_some_and(|text| text.trim().is_empty()) {
                format!(
                    "`{}` on `ref.{constructor}(\"{target}\")` must be non-empty when set",
                    argument.name
                )
            } else {
                continue;
            };
            let loc = self
                .locate(
                    argument.name,
                    constructor,
                    &target,
                    text,
                    field,
                    declaration.loc,
                )
                .unwrap_or(declaration.loc);
            let mut diagnostic =
                Diagnostic::new(Rule::SpecSchema, message).with_loc(Some(loc.clone()));
            if let Some(key) = declaration.entity {
                diagnostic = diagnostic.with_entity(key.clone());
            }
            diagnostics.push(diagnostic);
            reference.remove(argument.name);
        }
    }

    /// Best authored location for an evaluated argument. Literals that differ rule a call out. The
    /// rest rank by enclosing field, then by the nearest line after the declaration in its file.
    fn locate(
        &self,
        argument: &str,
        constructor: &str,
        target: &str,
        text: Option<&str>,
        field: &str,
        declared: &SourceLoc,
    ) -> Option<&SourceLoc> {
        self.sites
            .iter()
            .filter(|site| {
                site.argument.name == argument
                    && site.constructor == constructor
                    && site.builder.is_none()
                    && site.target.as_deref().is_none_or(|id| id == target)
                    && (site.text.is_none() || site.text.as_deref() == text)
            })
            .min_by_key(|site| {
                (
                    site.field.as_deref() != Some(field),
                    site.loc.file != declared.file,
                    site.loc.line < declared.line,
                    site.target.is_none(),
                    &site.loc,
                )
            })
            .map(|site| &site.loc)
    }
}

struct SiteWalker<'a> {
    file: &'a Path,
    /// Names under which the module imports `ael.ref`.
    ref_modules: Vec<String>,
    field: Option<String>,
    builder: Option<String>,
    sites: &'a mut Vec<ArgumentSite>,
}

impl SiteWalker<'_> {
    fn record(&mut self, call: &CallExpr, called: &str, builder: Option<&str>) {
        let target = call
            .args
            .first()
            .or_else(|| keyword(call, "slug"))
            .and_then(|expr| string_literal(&expr.node));
        for argument in &EDGE_ARGUMENTS {
            let Some(&(constructor, position)) =
                argument.positions.iter().find(|(name, _)| *name == called)
            else {
                continue;
            };
            let Some(value) = keyword(call, argument.name).or_else(|| call.args.get(position))
            else {
                continue;
            };
            self.sites.push(ArgumentSite {
                argument,
                constructor,
                target: target.clone(),
                text: string_literal(&value.node),
                field: self.field.clone(),
                builder: builder.map(str::to_owned),
                loc: SourceLoc {
                    file: self.file.to_path_buf(),
                    line: value.line,
                },
            });
        }
    }

    fn walk_entries(&mut self, items: &[NodeRef<ConfigEntry>]) {
        for item in items {
            let key = config_key(&item.node);
            let outer = self.field.clone();
            if key.is_some() {
                self.field = key;
            }
            self.walk_expr(&item.node.value.node);
            self.field = outer;
        }
    }
}

impl MutSelfWalker for SiteWalker<'_> {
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
        let builder = self.builder.take();
        if let Some(constructor) = ref_constructor(call, &self.ref_modules) {
            self.record(call, constructor, builder.as_deref());
        }
        self.builder = builder_receiver(call);
        self.walk_expr(&call.func.node);
        self.builder = None;
        for arg in &call.args {
            self.walk_expr(&arg.node);
        }
        for keyword in &call.keywords {
            self.walk_keyword(&keyword.node);
        }
    }
}

/// Name of the `ael.ref` constructor that `call` calls: `Component` for `ref.Component(...)`.
/// `None` for the schema of the same name in another module, such as `ael.Component(...)`.
///
/// `ref_modules` holds the names under which the calling module imports `ael.ref`.
pub(crate) fn ref_constructor<'a>(call: &'a CallExpr, ref_modules: &[String]) -> Option<&'a str> {
    match &call.func.node {
        Expr::Identifier(ident) => match ident.names.as_slice() {
            [module, constructor] if ref_modules.contains(&module.node) => {
                Some(constructor.node.as_str())
            }
            _ => None,
        },
        _ => None,
    }
}

/// `operation` or `state` when `call` calls that builder on another call.
pub(crate) fn builder_receiver(call: &CallExpr) -> Option<String> {
    matches!(&call.func.node, Expr::Selector(_))
        .then(|| callee_name(call))
        .flatten()
        .filter(|name| matches!(name.as_str(), "operation" | "state"))
}

/// Field that a config entry sets, when written as a name or a string literal.
pub(crate) fn config_key(entry: &ConfigEntry) -> Option<String> {
    match &entry.key.as_ref()?.node {
        Expr::Identifier(ident) => Some(ident.get_name()),
        Expr::StringLit(lit) => Some(lit.value.clone()),
        _ => None,
    }
}

/// Last segment of the called name: `operation` for `ref.Component(...).operation(...)`.
pub(crate) fn callee_name(call: &CallExpr) -> Option<String> {
    let names = match &call.func.node {
        Expr::Identifier(ident) => &ident.names,
        Expr::Selector(selector) => &selector.attr.node.names,
        _ => return None,
    };
    names.last().map(|name| name.node.clone())
}

pub(crate) fn keyword<'a>(call: &'a CallExpr, name: &str) -> Option<&'a NodeRef<Expr>> {
    call.keywords
        .iter()
        .find(|keyword| keyword.node.arg.node.get_name() == name)
        .and_then(|keyword| keyword.node.value.as_ref())
}

pub(crate) fn string_literal(expr: &Expr) -> Option<String> {
    match expr {
        Expr::StringLit(lit) => Some(lit.value.clone()),
        _ => None,
    }
}
