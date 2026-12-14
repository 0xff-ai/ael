//! Pass-1 KCL AST declaration scanner, extension schema hierarchy resolver,
//! and static `id` collision detection.

use std::collections::{BTreeMap, BTreeSet};

use ael_model::{Diagnostic, EntityId, EntityKey, EntityKind, Rule, SourceLoc};
use kcl_ast::ast::{ConfigExpr, Expr, SchemaExpr, Stmt};

use crate::layout::ParsedModule;

/// Inheritance index mapping repo-local extension schemas (from `.ael/ext/*.k` or local files)
/// to their parent schemas so every declaration resolves to its core [`EntityKind`].
#[derive(Debug, Clone, Default)]
pub struct SchemaHierarchy {
    parents: BTreeMap<String, String>,
}

impl SchemaHierarchy {
    /// Collect every `schema Child(Parent)` declaration across parsed KCL modules.
    #[must_use]
    pub fn from_modules(modules: &[ParsedModule]) -> Self {
        let mut parents = BTreeMap::new();
        for parsed in modules {
            for stmt in &parsed.module.body {
                if let Stmt::Schema(schema_stmt) = &stmt.node
                    && let Some(parent_ident) = &schema_stmt.parent_name
                {
                    let child = schema_stmt.name.node.clone();
                    let parent = parent_ident.node.get_name();
                    parents.insert(child, parent);
                }
            }
        }
        Self { parents }
    }

    /// Resolve a schema name (built-in core schema or repo-local extension subclass) to its core [`EntityKind`].
    #[must_use]
    pub fn resolve(&self, schema_name: &str) -> Option<EntityKind> {
        if let Some(kind) = EntityKind::from_schema_name(schema_name) {
            return Some(kind);
        }
        let leaf = schema_name.rsplit('.').next().unwrap_or(schema_name);
        let mut cur = leaf;
        let mut visited = BTreeSet::new();
        while visited.insert(cur) {
            let Some(parent) = self.parents.get(cur) else {
                break;
            };
            if let Some(kind) = EntityKind::from_schema_name(parent) {
                return Some(kind);
            }
            cur = parent.rsplit('.').next().unwrap_or(parent);
        }
        None
    }

    /// Scan parsed KCL modules for entity declarations, resolving repo-local extension subclasses
    /// through `self` and emitting [`Rule::SpecDuplicateId`] diagnostics for duplicate
    /// `id` within an [`EntityKind`].
    #[must_use]
    pub fn discover_entities(
        &self,
        modules: &[ParsedModule],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Vec<DiscoveredEntity> {
        let mut out = Vec::new();
        let mut seen_ids: BTreeSet<EntityKey> = BTreeSet::new();

        for parsed in modules {
            let tree_name = parsed.module.body.iter().find_map(|stmt| match &stmt.node {
                Stmt::Import(import) if import.path.node == "ael.author" => {
                    Some(format!("{}.ComponentTree", import.name))
                }
                _ => None,
            });
            let mut record = |kind, raw_id: String, line| {
                let Ok(id) = EntityId::try_from(raw_id) else {
                    return;
                };
                let loc = SourceLoc {
                    file: parsed.path.clone(),
                    line,
                };

                let key = EntityKey::from_id(kind, id);
                if !seen_ids.insert(key.clone()) {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::SpecDuplicateId,
                            format!("duplicate entity id `{}` for kind `{kind}`", key.id),
                        )
                        .with_entity(key.clone())
                        .with_loc(Some(loc.clone())),
                    );
                }

                out.push(DiscoveredEntity { key, loc });
            };

            for stmt in &parsed.module.body {
                let schema_expr = match &stmt.node {
                    Stmt::Expr(expr_stmt) => expr_stmt.exprs.first().and_then(|e| match &e.node {
                        Expr::Schema(s) => Some((s, e.line)),
                        _ => None,
                    }),
                    Stmt::Assign(assign) => match &assign.value.node {
                        Expr::Schema(s) => Some((s, assign.value.line)),
                        _ => None,
                    },
                    Stmt::Unification(unif) => Some((&unif.value.node, unif.value.line)),
                    _ => None,
                };

                let Some((schema_expr, line)) = schema_expr else {
                    continue;
                };

                let name = schema_expr.name.node.get_name();
                if tree_name.as_ref() == Some(&name) {
                    if let Some(owner) = extract_entity_id(EntityKind::Component, schema_expr) {
                        for_each_child(&schema_expr.config.node, &owner, &mut record);
                        record(EntityKind::Component, owner, line);
                    }
                } else if let Some(kind) = self.resolve(&name)
                    && let Some(id) = extract_entity_id(kind, schema_expr)
                {
                    record(kind, id, line);
                }
            }
        }

        out.sort_by(|a, b| a.key.cmp(&b.key));

        out
    }
}

// Computed keys have no literal declaration site. Evaluation still supplies their identity.
fn for_each_child(config: &Expr, owner: &str, mut record: impl FnMut(EntityKind, String, u64)) {
    for (field, child_kind) in [
        ("states", EntityKind::State),
        ("operations", EntityKind::Operation),
        ("configs", EntityKind::Config),
    ] {
        let Some(Expr::Config(children)) = find_config_value(config, field) else {
            continue;
        };
        for child in &children.items {
            let Some(key) = &child.node.key else { continue };
            let slug = match &key.node {
                Expr::Identifier(id) => id.get_name(),
                Expr::StringLit(lit) => lit.value.clone(),
                _ => continue,
            };
            record(child_kind, format!("{owner}::{slug}"), key.line);
        }
    }
}

/// Statically discovered entity metadata prior to KCL evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredEntity {
    pub key: EntityKey,
    pub loc: SourceLoc,
}

fn extract_entity_id(kind: EntityKind, schema_expr: &SchemaExpr) -> Option<String> {
    if matches!(
        kind,
        EntityKind::State | EntityKind::Operation | EntityKind::Config
    ) {
        let comp_expr = schema_expr.args.first().map(|a| &a.node).or_else(|| {
            schema_expr.kwargs.iter().find_map(|kw| {
                (kw.node.arg.node.get_name() == "comp")
                    .then(|| kw.node.value.as_ref().map(|v| &v.node))
                    .flatten()
            })
        })?;
        let slug_expr = schema_expr.args.get(1).map(|a| &a.node).or_else(|| {
            schema_expr.kwargs.iter().find_map(|kw| {
                (kw.node.arg.node.get_name() == "slug")
                    .then(|| kw.node.value.as_ref().map(|v| &v.node))
                    .flatten()
            })
        })?;
        let comp_id = extract_component_ref_id(comp_expr)?;
        let Expr::StringLit(slug_lit) = slug_expr else {
            return None;
        };
        if comp_id.is_empty() || slug_lit.value.is_empty() {
            return None;
        }
        return Some(format!("{comp_id}::{}", slug_lit.value));
    }

    if let Some(first_arg) = schema_expr.args.first()
        && let Expr::StringLit(lit) = &first_arg.node
    {
        return Some(lit.value.clone());
    }
    for kw in &schema_expr.kwargs {
        if kw.node.arg.node.get_name() == "slug"
            && let Some(val) = &kw.node.value
            && let Expr::StringLit(lit) = &val.node
        {
            return Some(lit.value.clone());
        }
    }
    None
}

fn extract_component_ref_id(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Call(call) => {
            if let Some(first_arg) = call.args.first()
                && let Expr::StringLit(lit) = &first_arg.node
            {
                return Some(lit.value.clone());
            }
            for kw in &call.keywords {
                if matches!(kw.node.arg.node.get_name().as_str(), "slug" | "id")
                    && let Some(val) = &kw.node.value
                    && let Expr::StringLit(lit) = &val.node
                {
                    return Some(lit.value.clone());
                }
            }
            None
        }
        Expr::Schema(s) => {
            if let Some(Expr::StringLit(lit)) = find_config_value(&s.config.node, "id") {
                return Some(lit.value.clone());
            }
            None
        }
        _ => None,
    }
}

fn find_config_value<'a>(expr: &'a Expr, key_name: &str) -> Option<&'a Expr> {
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
