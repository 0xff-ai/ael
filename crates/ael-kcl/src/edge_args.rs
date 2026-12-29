//! Placement of the `ref.component(...)` and `ref.interface(...)` arguments that describe an edge,
//! and positional arguments of `impl.symbol(...)`.
//!
//! `per` and `reason` belong to a `Component.forbids` entry and `purpose` to a `Component.uses`
//! entry, but the schema records them on `ComponentRef` and `InterfaceRef`, which many fields accept.
//! KCL cannot restrict an argument to one field, and it locates a `check` inside a reference
//! constructor in the generated schema instead of the caller. So the
//! compiler checks the evaluated values, which see through helpers and variables, and takes the
//! line from the parsed source.

use std::path::Path;

use ael_model::{Diagnostic, EntityKey, EntityKind, Rule, SourceLoc};
use kcl_ast::ast::{CallExpr, ConfigEntry, ConfigExpr, ConfigIfEntryExpr, Expr, NodeRef, Stmt};
use kcl_ast::walker::MutSelfWalker;
use serde_json::{Map, Value};

use crate::layout::ParsedModule;

/// Argument of a reference constructor that is valid only on the references of one `Component` field.
#[derive(Debug)]
struct EdgeArgument {
    name: &'static str,
    /// Each `ref.<kind>` constructor that takes the argument, with its zero-based position in that
    /// signature (`schema/ael/ref/ref.k`).
    positions: &'static [(EntityKind, usize)],
    /// `Component` field whose references accept the argument.
    field: &'static str,
}

static EDGE_ARGUMENTS: [EdgeArgument; 3] = [
    EdgeArgument {
        name: "reason",
        positions: &[(EntityKind::Component, 1)],
        field: "forbids",
    },
    EdgeArgument {
        name: "per",
        positions: &[(EntityKind::Component, 2)],
        field: "forbids",
    },
    EdgeArgument {
        name: "purpose",
        positions: &[(EntityKind::Component, 3), (EntityKind::Interface, 1)],
        field: "uses",
    },
];

/// Kind that a `ref` constructor taking edge arguments builds. `None` for any other name.
fn constructed_kind(constructor: &str) -> Option<EntityKind> {
    [EntityKind::Component, EntityKind::Interface]
        .into_iter()
        .find(|kind| kind.as_str() == constructor)
}

/// One edge argument passed to a reference constructor in authored source.
#[derive(Debug)]
struct ArgumentSite {
    argument: &'static EdgeArgument,
    /// Kind of the reference that the constructor builds.
    kind: EntityKind,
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
                let kind = map
                    .get("kind")
                    .and_then(Value::as_str)
                    .and_then(constructed_kind);
                if let Some(kind) = kind {
                    self.check_reference(map, kind, field, declaration, diagnostics);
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
        kind: EntityKind,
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
                    "`{}` on `ref.{kind}(\"{target}\")` is valid only in `Component.{}`, not in `{field}` of {}",
                    argument.name, argument.field, declaration.label
                )
            } else if text.is_some_and(|text| text.trim().is_empty()) {
                format!(
                    "`{}` on `ref.{kind}(\"{target}\")` must be non-empty when set",
                    argument.name
                )
            } else {
                continue;
            };
            let loc = self
                .locate(argument.name, kind, &target, text, field, declaration.loc)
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
        kind: EntityKind,
        target: &str,
        text: Option<&str>,
        field: &str,
        declared: &SourceLoc,
    ) -> Option<&SourceLoc> {
        self.sites
            .iter()
            .filter(|site| {
                site.argument.name == argument
                    && site.kind == kind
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

/// Report a second positional argument of `impl.symbol(...)`, on its line.
///
/// That position once took a file. KCL would bind the path to `purpose`, or drop it when `purpose`
/// is also set, and report neither. It reports a third positional argument itself.
pub(crate) fn symbol_file_arguments(parsed: &ParsedModule) -> Vec<Diagnostic> {
    let modules = parsed
        .module
        .body
        .iter()
        .filter_map(|stmt| match &stmt.node {
            Stmt::Import(import) if import.path.node == "ael.impl" => Some(
                import
                    .asname
                    .as_ref()
                    .map_or_else(|| "impl".to_owned(), |name| name.node.clone()),
            ),
            _ => None,
        })
        .collect();
    let mut walker = SymbolCallWalker {
        file: &parsed.path,
        modules,
        diagnostics: Vec::new(),
    };
    if !walker.modules.is_empty() {
        walker.walk_module(&parsed.module);
    }
    walker.diagnostics
}

struct SymbolCallWalker<'a> {
    file: &'a Path,
    /// Names under which the module imports `ael.impl`.
    modules: Vec<String>,
    diagnostics: Vec<Diagnostic>,
}

impl MutSelfWalker for SymbolCallWalker<'_> {
    fn walk_call_expr(&mut self, call: &CallExpr) {
        if let Expr::Identifier(ident) = &call.func.node
            && let [module, function] = ident.names.as_slice()
            && function.node == "symbol"
            && self.modules.contains(&module.node)
            && let [_, second] = call.args.as_slice()
        {
            self.diagnostics.push(
                Diagnostic::new(
                    Rule::SpecSchema,
                    "`impl.symbol` takes only the name by position: a symbol has no file, and a purpose is written `purpose = \"...\"`",
                )
                .with_loc(Some(SourceLoc {
                    file: self.file.to_path_buf(),
                    line: second.line,
                })),
            );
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

struct SiteWalker<'a> {
    file: &'a Path,
    field: Option<String>,
    builder: Option<String>,
    sites: &'a mut Vec<ArgumentSite>,
}

impl SiteWalker<'_> {
    fn record(&mut self, call: &CallExpr, kind: EntityKind, builder: Option<&str>) {
        let target = call
            .args
            .first()
            .or_else(|| keyword(call, "slug"))
            .and_then(|expr| string_literal(&expr.node));
        for argument in &EDGE_ARGUMENTS {
            let Some(&(_, position)) = argument.positions.iter().find(|(of, _)| *of == kind) else {
                continue;
            };
            let Some(value) = keyword(call, argument.name).or_else(|| call.args.get(position))
            else {
                continue;
            };
            self.sites.push(ArgumentSite {
                argument,
                kind,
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
            let key = item.node.key.as_ref().and_then(|key| match &key.node {
                Expr::Identifier(ident) => Some(ident.get_name()),
                Expr::StringLit(lit) => Some(lit.value.clone()),
                _ => None,
            });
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
        let callee = callee_name(call);
        if let Some(kind) = callee.as_deref().and_then(constructed_kind) {
            self.record(call, kind, builder.as_deref());
        }
        if matches!(&call.func.node, Expr::Selector(_)) {
            self.builder = callee.filter(|name| matches!(name.as_str(), "operation" | "state"));
        }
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

/// Last segment of the called name: `component` for `ref.component(...)`.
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
