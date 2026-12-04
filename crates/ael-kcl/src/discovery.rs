//! Pass-1 KCL AST declaration scanner, extension schema hierarchy resolver,
//! and static `id`/`alias` collision detection.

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
    /// through `self` and emitting [`Rule::ModelDuplicateId`] diagnostics for duplicate
    /// `id` or colliding `aliases` within an [`EntityKind`].
    #[must_use]
    pub fn discover_entities(
        &self,
        modules: &[ParsedModule],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Vec<DiscoveredEntity> {
        let mut out = Vec::new();
        let mut seen_ids: BTreeSet<EntityKey> = BTreeSet::new();

        for parsed in modules {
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
                let Some(kind) = self.resolve(&name) else {
                    continue;
                };
                let Some(raw_id) = extract_entity_id(kind, schema_expr) else {
                    continue;
                };
                let Ok(id) = EntityId::try_from(raw_id) else {
                    continue;
                };
                let aliases = extract_config_string_list(&schema_expr.config.node, "aliases")
                    .into_iter()
                    .filter_map(|raw| EntityId::try_from(raw).ok())
                    .collect();
                let loc = SourceLoc {
                    file: parsed.path.clone(),
                    line,
                };

                let key = EntityKey::from_id(kind, id);
                if !seen_ids.insert(key.clone()) {
                    diagnostics.push(
                        Diagnostic::new(
                            Rule::ModelDuplicateId,
                            format!("duplicate entity id `{}` for kind `{kind}`", key.id),
                        )
                        .with_entity(key.clone())
                        .with_loc(Some(loc.clone())),
                    );
                }

                out.push(DiscoveredEntity { key, aliases, loc });
            }
        }

        out.sort_by(|a, b| a.key.cmp(&b.key));
        check_alias_collisions(&out, diagnostics);

        out
    }
}

/// Statically discovered entity metadata prior to KCL evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredEntity {
    pub key: EntityKey,
    pub aliases: Vec<EntityId>,
    pub loc: SourceLoc,
}

fn check_alias_collisions(discovered: &[DiscoveredEntity], diagnostics: &mut Vec<Diagnostic>) {
    let id_set: BTreeSet<&EntityKey> = discovered.iter().map(|item| &item.key).collect();
    let mut alias_owners: BTreeMap<EntityKey, &EntityKey> = BTreeMap::new();

    for item in discovered {
        for alias in &item.aliases {
            let alias_key = EntityKey::from_id(item.key.kind, alias.clone());
            if id_set.contains(&alias_key) {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::ModelDuplicateId,
                        format!(
                            "{} declares alias `{alias}` that collides with existing entity {alias_key}",
                            item.key
                        ),
                    )
                    .with_entity(item.key.clone())
                    .with_loc(Some(item.loc.clone())),
                );
            } else if let Some(prev) = alias_owners.get(&alias_key) {
                diagnostics.push(
                    Diagnostic::new(
                        Rule::ModelDuplicateId,
                        format!(
                            "{} declares duplicate alias `{alias}` already claimed by {prev}",
                            item.key
                        ),
                    )
                    .with_entity(item.key.clone())
                    .with_loc(Some(item.loc.clone())),
                );
            } else {
                alias_owners.insert(alias_key, &item.key);
            }
        }
    }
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

fn extract_config_string_list(expr: &Expr, key_name: &str) -> Vec<String> {
    let Some(Expr::List(list)) = find_config_value(expr, key_name) else {
        return Vec::new();
    };
    list.elts
        .iter()
        .filter_map(|elt| match &elt.node {
            Expr::StringLit(lit) => Some(lit.value.clone()),
            _ => None,
        })
        .collect()
}
