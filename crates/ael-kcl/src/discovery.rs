//! Pass-1 KCL AST declaration scanner, extension schema hierarchy resolver,
//! and static `id` collision detection.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ael_model::{Diagnostic, EntityId, EntityKey, EntityKind, PackId, Rule, SourceLoc};
use kcl_ast::ast::{CallExpr, ConfigExpr, Expr, SchemaExpr, Stmt};

use crate::binds::{BindIndex, ModuleScope, detached_binds, disabled_pack_imports};
use crate::edge_args::callee_name;
use crate::layout::ParsedModule;

/// Inheritance index mapping repo-local extension schemas (from `.ael/ext/*.k` or local files)
/// to their parent schemas so every declaration resolves to its core [`EntityKind`].
#[derive(Debug, Clone, Default)]
pub struct SchemaHierarchy {
    parents: BTreeMap<String, String>,
    /// Schemas whose direct parent is `<ael_alias>.Regime`.
    ael_regime_children: BTreeSet<String>,
}

impl SchemaHierarchy {
    /// Collect every `schema Child(Parent)` declaration across parsed KCL modules.
    #[must_use]
    pub fn from_modules(modules: &[ParsedModule]) -> Self {
        let mut parents = BTreeMap::new();
        let mut ael_regime_children = BTreeSet::new();
        for parsed in modules {
            let ael_modules = parsed.names_of_import("ael");
            for stmt in &parsed.module.body {
                if let Stmt::Schema(schema_stmt) = &stmt.node
                    && let Some(parent_ident) = &schema_stmt.parent_name
                {
                    let child = schema_stmt.name.node.clone();
                    let parent = parent_ident.node.get_name();
                    if is_ael_schema(&parent, "Regime", &ael_modules) {
                        ael_regime_children.insert(child.clone());
                    }
                    parents.insert(child, parent);
                }
            }
        }
        Self {
            parents,
            ael_regime_children,
        }
    }

    fn is_ael_regime(&self, parent: &str, ael_modules: &[String]) -> bool {
        if is_ael_schema(parent, "Regime", ael_modules) {
            return true;
        }
        let mut cur = parent.rsplit('.').next().unwrap_or(parent);
        let mut visited = BTreeSet::new();
        while visited.insert(cur) {
            if self.ael_regime_children.contains(cur) {
                return true;
            }
            let Some(next) = self.parents.get(cur) else {
                break;
            };
            cur = next.rsplit('.').next().unwrap_or(next);
        }
        false
    }

    fn resolve_via<T>(&self, schema_name: &str, parse: impl Fn(&str) -> Option<T>) -> Option<T> {
        if let Some(kind) = parse(schema_name) {
            return Some(kind);
        }
        let mut cur = schema_name.rsplit('.').next().unwrap_or(schema_name);
        let mut visited = BTreeSet::new();
        while visited.insert(cur) {
            let Some(parent) = self.parents.get(cur) else {
                break;
            };
            if let Some(kind) = parse(parent) {
                return Some(kind);
            }
            cur = parent.rsplit('.').next().unwrap_or(parent);
        }
        None
    }

    /// Resolve a schema name (built-in core schema or repo-local extension subclass) to its core [`EntityKind`].
    #[must_use]
    pub fn resolve(&self, schema_name: &str) -> Option<EntityKind> {
        self.resolve_via(schema_name, EntityKind::from_schema_name)
    }

    /// Resolve a schema name (built-in core schema or repo-local extension subclass) to its Context
    /// kind (`System` or `Term`), if any.
    #[must_use]
    pub(crate) fn resolve_context(&self, schema_name: &str) -> Option<ContextKind> {
        self.resolve_via(schema_name, ContextKind::from_schema_name)
    }

    /// Scan parsed KCL modules for anonymous Context declarations (`ael.System`, `ael.Term`, or
    /// repo-local subclasses) to capture deterministic source locations prior to KCL evaluation.
    #[must_use]
    pub(crate) fn discover_context<'a>(
        &self,
        modules: impl IntoIterator<Item = &'a ParsedModule>,
    ) -> Vec<DiscoveredContext> {
        let mut out = Vec::new();
        for parsed in modules {
            for stmt in &parsed.module.body {
                for (schema_expr, line) in stmt_schema_exprs(&stmt.node) {
                    let name = schema_expr.name.node.get_name();
                    let Some(kind) = self.resolve_context(&name) else {
                        continue;
                    };
                    let title = match find_config_value(&schema_expr.config.node, "title") {
                        Some(Expr::StringLit(lit)) => Some(lit.value.clone()),
                        _ => None,
                    };
                    out.push(DiscoveredContext {
                        kind,
                        title,
                        loc: SourceLoc {
                            file: parsed.path.clone(),
                            line,
                        },
                    });
                }
            }
        }
        out.sort_by(|a, b| {
            a.loc
                .file
                .cmp(&b.loc.file)
                .then(a.loc.line.cmp(&b.loc.line))
        });
        out
    }

    /// Scan parsed change modules for `change.Change` declarations, or repo-local subclasses, in
    /// source order.
    #[must_use]
    pub(crate) fn discover_changes(&self, modules: &[ParsedModule]) -> Vec<DiscoveredChange> {
        let is_change = |name: &str| (name.rsplit('.').next() == Some("Change")).then_some(());
        let mut out = Vec::new();
        for parsed in modules {
            for stmt in &parsed.module.body {
                for (schema_expr, line) in stmt_schema_exprs(&stmt.node) {
                    let name = schema_expr.name.node.get_name();
                    if self.resolve_via(&name, is_change).is_none() {
                        continue;
                    }
                    let waiver_spans = match find_config_value(&schema_expr.config.node, "waivers")
                    {
                        Some(Expr::List(list)) => list
                            .elts
                            .iter()
                            .map(|item| (item.line, item.end_line.max(item.line)))
                            .collect(),
                        _ => Vec::new(),
                    };
                    out.push(DiscoveredChange {
                        id: extract_entity_id(schema_expr),
                        waiver_spans,
                        loc: SourceLoc {
                            file: parsed.path.clone(),
                            line,
                        },
                    });
                }
            }
        }
        out
    }

    /// Fields declared by repo-local extensions of `ael.Regime`, direct or indirect, in module and
    /// declaration order.
    #[must_use]
    pub(crate) fn discover_regime_fields(&self, modules: &[ParsedModule]) -> Vec<RegimeField> {
        let mut out = Vec::new();
        for parsed in modules {
            let ael_modules = parsed.names_of_import("ael");
            for stmt in &parsed.module.body {
                let Stmt::Schema(schema) = &stmt.node else {
                    continue;
                };
                // Resolve the parent: the extension itself is usually named `Regime` too.
                if !schema
                    .parent_name
                    .as_ref()
                    .is_some_and(|parent| self.is_ael_regime(&parent.node.get_name(), &ael_modules))
                {
                    continue;
                }
                for member in &schema.body {
                    if let Stmt::SchemaAttr(attr) = &member.node
                        && !attr.name.node.starts_with('_')
                    {
                        out.push(RegimeField {
                            name: attr.name.node.clone(),
                            loc: SourceLoc {
                                file: parsed.path.clone(),
                                line: member.line,
                            },
                        });
                    }
                }
            }
        }
        out
    }

    /// Scan parsed KCL modules for entity declarations, resolving repo-local extension subclasses
    /// through `self`. A second literal `id` within an [`EntityKind`] is a
    /// [`Rule::SpecDuplicateId`] at its own location that names the location of the first.
    /// Also indexes the `binds` of each declaration.
    #[must_use]
    pub(crate) fn discover_entities(
        &self,
        modules: &[ParsedModule],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> (Vec<DiscoveredEntity>, BindIndex) {
        let mut out = Vec::new();
        let mut binds = BindIndex::default();
        let mut first_locs: BTreeMap<EntityKey, SourceLoc> = BTreeMap::new();

        for parsed in modules {
            let scope = ModuleScope::new(parsed);
            for stmt in &parsed.module.body {
                for (schema_expr, line) in stmt_schema_exprs(&stmt.node) {
                    let name = schema_expr.name.node.get_name();
                    let Some(kind) = self.resolve(&name) else {
                        continue;
                    };
                    let Some(raw_id) = extract_entity_id(schema_expr) else {
                        continue;
                    };
                    let Ok(id) = EntityId::try_from(raw_id) else {
                        continue;
                    };
                    let loc = SourceLoc {
                        file: parsed.path.clone(),
                        line,
                    };

                    let key = EntityKey::from_id(kind, id);
                    if let Some(first) = first_locs.get(&key) {
                        diagnostics.push(
                            Diagnostic::new(
                                Rule::SpecDuplicateId,
                                format!(
                                    "duplicate entity id `{}` for kind `{kind}`, first declared at {}:{}",
                                    key.id,
                                    first.file.display(),
                                    first.line
                                ),
                            )
                            .with_entity(key.clone())
                            .with_loc(Some(loc.clone())),
                        );
                    } else {
                        first_locs.insert(key.clone(), loc.clone());
                    }

                    binds.insert(key.clone(), loc.clone(), schema_expr, &scope);
                    out.push(DiscoveredEntity { key, loc });
                }
            }
        }

        out.sort_by(|a, b| a.key.cmp(&b.key));

        (out, binds)
    }

    /// Reports every `Bind` that stands outside an entity, and every import of a pack that is not
    /// enabled. Returns the files that have one: evaluating them would add follow-up errors.
    pub(crate) fn check_bind_placement(
        modules: &[ParsedModule],
        packs_path: Option<&Path>,
        enabled: &BTreeSet<PackId>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> BTreeSet<PathBuf> {
        let mut files = BTreeSet::new();
        for parsed in modules {
            let mut found = disabled_pack_imports(parsed, packs_path, enabled);
            let ref_vars = ref_variables(parsed);
            found.extend(detached_binds(parsed, &ModuleScope::new(parsed), |expr| {
                extract_ref_entity_key(expr, &ref_vars)
            }));
            if !found.is_empty() {
                files.insert(parsed.path.clone());
                diagnostics.extend(found);
            }
        }
        files
    }
}

/// References to entities that top-level variables of one module hold.
fn ref_variables(parsed: &ParsedModule) -> BTreeMap<String, EntityKey> {
    let mut variables = BTreeMap::new();
    for stmt in &parsed.module.body {
        if let Stmt::Assign(assign) = &stmt.node
            && let Some(target) = assign.targets.first()
            && let Some(key) = extract_ref_entity_key(&assign.value.node, &variables)
        {
            variables.insert(target.node.get_name().to_owned(), key);
        }
    }
    variables
}

/// Statically discovered entity metadata prior to KCL evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredEntity {
    pub key: EntityKey,
    pub loc: SourceLoc,
}

/// Statically discovered `change.Change` prior to KCL evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiscoveredChange {
    /// Argument of the declaration, when written as a string literal.
    pub(crate) id: Option<String>,
    /// Inclusive `(start_line, end_line)` span of each entry of `waivers`, when written as a list.
    pub(crate) waiver_spans: Vec<(u64, u64)>,
    pub(crate) loc: SourceLoc,
}

fn is_ael_schema(name: &str, schema_name: &str, ael_modules: &[String]) -> bool {
    let Some((module, leaf)) = name.split_once('.') else {
        return false;
    };
    leaf == schema_name && ael_modules.iter().any(|alias| alias == module)
}

/// Field declared by a repo-local extension of `ael.Regime`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RegimeField {
    pub(crate) name: String,
    pub(crate) loc: SourceLoc,
}

/// Core Context declaration kind (`ael.System` or `ael.Term`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ContextKind {
    System,
    Term,
}

impl ContextKind {
    /// Parse a KCL schema reference (e.g. `"System"`, `"ael.System"`, `"Term"`, `"ael.Term"`).
    #[must_use]
    fn from_schema_name(schema_name: &str) -> Option<Self> {
        match schema_name.rsplit('.').next().unwrap_or(schema_name) {
            "System" => Some(Self::System),
            "Term" => Some(Self::Term),
            _ => None,
        }
    }
}

/// Statically discovered Context declaration metadata prior to KCL evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiscoveredContext {
    pub(crate) kind: ContextKind,
    pub(crate) title: Option<String>,
    pub(crate) loc: SourceLoc,
}

fn stmt_schema_exprs(stmt: &Stmt) -> Vec<(&SchemaExpr, u64)> {
    let mut out = Vec::new();
    match stmt {
        Stmt::Expr(expr_stmt) => {
            for expr in &expr_stmt.exprs {
                collect_schema_exprs(&expr.node, expr.line, &mut out);
            }
        }
        Stmt::Assign(assign) => {
            collect_schema_exprs(&assign.value.node, assign.value.line, &mut out);
        }
        Stmt::Unification(unif) => out.push((&unif.value.node, unif.value.line)),
        _ => {}
    }
    out
}

fn collect_schema_exprs<'a>(expr: &'a Expr, line: u64, out: &mut Vec<(&'a SchemaExpr, u64)>) {
    match expr {
        Expr::Schema(schema) => out.push((schema, line)),
        Expr::List(list) => {
            for item in &list.elts {
                collect_schema_exprs(&item.node, item.line, out);
            }
        }
        _ => {}
    }
}

fn extract_entity_id(schema_expr: &SchemaExpr) -> Option<String> {
    if let Some(first_arg) = schema_expr.args.first()
        && let Expr::StringLit(lit) = &first_arg.node
    {
        return Some(lit.value.clone());
    }
    for kw in &schema_expr.kwargs {
        if kw.node.arg.node.get_name() == "_id"
            && let Some(val) = &kw.node.value
            && let Expr::StringLit(lit) = &val.node
        {
            return Some(lit.value.clone());
        }
    }
    None
}

fn call_string_arg(call: &CallExpr) -> Option<&str> {
    call.args
        .first()
        .and_then(|arg| match &arg.node {
            Expr::StringLit(lit) => Some(lit.value.as_str()),
            _ => None,
        })
        .or_else(|| {
            call.keywords.iter().find_map(|kw| {
                matches!(kw.node.arg.node.get_name().as_str(), "id" | "_id")
                    .then(|| kw.node.value.as_ref())
                    .flatten()
                    .and_then(|val| match &val.node {
                        Expr::StringLit(lit) => Some(lit.value.as_str()),
                        _ => None,
                    })
            })
        })
}

fn extract_ref_entity_key(
    expr: &Expr,
    ref_vars: &BTreeMap<String, EntityKey>,
) -> Option<EntityKey> {
    match expr {
        Expr::Identifier(ident) => ref_vars.get(&ident.get_name()).cloned(),
        Expr::Call(call) => {
            let id = call_string_arg(call)?;
            if id.is_empty() {
                return None;
            }
            let callee = callee_name(call)?;
            let kind = EntityKind::from_schema_name(&callee)?;
            let id = EntityId::try_from(id.to_owned()).ok()?;
            Some(EntityKey::from_id(kind, id))
        }
        Expr::Schema(schema) => {
            let name = schema.name.node.get_name();
            let leaf = name.rsplit('.').next().unwrap_or(&name);
            let kind = leaf
                .strip_suffix("Ref")
                .and_then(EntityKind::from_schema_name)?;
            let Expr::StringLit(id_lit) = find_config_value(&schema.config.node, "id")? else {
                return None;
            };
            let id = EntityId::try_from(id_lit.value.clone()).ok()?;
            Some(EntityKey::from_id(kind, id))
        }
        _ => None,
    }
}

pub(crate) fn find_config_value<'a>(expr: &'a Expr, key_name: &str) -> Option<&'a Expr> {
    let Expr::Config(ConfigExpr { items }) = expr else {
        return None;
    };
    for item in items {
        let Some(key) = &item.node.key else {
            continue;
        };
        let matches_key = match &key.node {
            Expr::Identifier(ident) => ident.get_name() == key_name,
            Expr::StringLit(lit) => lit.value == key_name,
            _ => false,
        };
        if matches_key {
            return Some(&item.node.value.node);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_in_a_list_are_located_at_their_own_lines() {
        let dir = tempfile::tempdir().unwrap();
        crate::init_workspace_with_ignores(dir.path(), Some("demo"), &[], &[]).unwrap();
        std::fs::write(
            dir.path().join(".ael/system.k"),
            r#"import ael

components = [
    ael.Component("alpha") { title = "Alpha", statement = "Alpha." }
    ael.Component("beta") { title = "Beta", statement = "Beta." }
]
"#,
        )
        .unwrap();
        let ws = crate::load_workspace(dir.path()).unwrap();
        for (key, line) in [("component.alpha", 4), ("component.beta", 5)] {
            let key: EntityKey = key.parse().unwrap();
            assert_eq!(ws.graph.entities[&key].loc.as_ref().unwrap().line, line);
        }
    }
}
