//! Pass-1 KCL AST declaration scanner, extension schema hierarchy resolver,
//! and static `id` collision detection.

use std::collections::{BTreeMap, BTreeSet};

use ael_model::{Diagnostic, EntityId, EntityKey, EntityKind, PackId, Rule, SourceLoc};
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
            }
        }

        out.sort_by(|a, b| a.key.cmp(&b.key));

        out
    }

    /// Resolve a schema name (built-in pack schema or repo-local `.ael/ext/` subclass) to its
    /// owning `(PackId, base_schema)` pair.
    #[must_use]
    pub fn resolve_pack_base(&self, schema_name: &str) -> Option<(PackId, &'static str)> {
        if let Some(direct) = match_builtin_pack_schema(schema_name) {
            return Some(direct);
        }
        let leaf = schema_name.rsplit('.').next().unwrap_or(schema_name);
        let mut cur = leaf;
        let mut visited = BTreeSet::new();
        while visited.insert(cur) {
            let Some(parent) = self.parents.get(cur) else {
                break;
            };
            if let Some(direct) = match_builtin_pack_schema(parent) {
                return Some(direct);
            }
            cur = parent.rsplit('.').next().unwrap_or(parent);
        }
        None
    }

    /// Scan parsed KCL modules for pack record declarations (`security.Label`, `work.Milestone`,
    /// `work.Item`, and any `.ael/ext/*.k` subclasses) to preserve exact concrete schema names
    /// and source file/line locations.
    #[must_use]
    pub fn discover_pack_records(&self, modules: &[ParsedModule]) -> Vec<DiscoveredPackRecord> {
        let mut out = Vec::new();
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
                let Some((pack, base_schema)) = self.resolve_pack_base(&name) else {
                    continue;
                };
                let id = extract_pack_record_id(schema_expr);
                let target_id = extract_pack_record_target_id(schema_expr);
                out.push(DiscoveredPackRecord {
                    pack,
                    schema: name,
                    base_schema,
                    id,
                    target_id,
                    loc: SourceLoc {
                        file: parsed.path.clone(),
                        line,
                    },
                });
            }
        }
        out
    }
}

/// Statically discovered pack record metadata prior to KCL evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredPackRecord {
    pub pack: PackId,
    pub schema: String,
    pub base_schema: &'static str,
    pub id: Option<String>,
    pub target_id: Option<String>,
    pub loc: SourceLoc,
}

fn match_builtin_pack_schema(schema_name: &str) -> Option<(PackId, &'static str)> {
    match schema_name {
        "security.Label" => Some((PackId::Security, "security.Label")),
        "work.Milestone" => Some((PackId::Work, "work.Milestone")),
        "work.Item" => Some((PackId::Work, "work.Item")),
        _ => {
            if let Some((prefix, leaf)) = schema_name.rsplit_once('.') {
                if prefix == "impl" {
                    return None;
                }
                return match leaf {
                    "Milestone" => Some((PackId::Work, "work.Milestone")),
                    "Item" => Some((PackId::Work, "work.Item")),
                    _ => None,
                };
            }
            None
        }
    }
}

fn extract_pack_record_id(schema_expr: &SchemaExpr) -> Option<String> {
    if let Some(first_arg) = schema_expr.args.first()
        && let Expr::StringLit(lit) = &first_arg.node
        && !lit.value.is_empty()
    {
        return Some(lit.value.clone());
    }
    for kw in &schema_expr.kwargs {
        if kw.node.arg.node.get_name() == "slug"
            && let Some(val) = &kw.node.value
            && let Expr::StringLit(lit) = &val.node
            && !lit.value.is_empty()
        {
            return Some(lit.value.clone());
        }
    }
    if let Some(Expr::StringLit(lit)) = find_config_value(&schema_expr.config.node, "id")
        && !lit.value.is_empty()
    {
        return Some(lit.value.clone());
    }
    None
}

fn schema_argument<'a>(expr: &'a SchemaExpr, position: usize, name: &str) -> Option<&'a Expr> {
    expr.args.get(position).map(|arg| &arg.node).or_else(|| {
        expr.kwargs
            .iter()
            .filter(|kw| kw.node.arg.node.get_name() == name)
            .find_map(|kw| kw.node.value.as_ref().map(|value| &value.node))
    })
}

fn extract_pack_record_target_id(schema_expr: &SchemaExpr) -> Option<String> {
    let target_expr = schema_argument(schema_expr, 0, "target")
        .or_else(|| find_config_value(&schema_expr.config.node, "target"))?;
    extract_component_ref_id(target_expr)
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
        let comp_expr = schema_argument(schema_expr, 0, "comp")?;
        let slug_expr = schema_argument(schema_expr, 1, "slug")?;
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
/// Return `true` iff a `.ael/kcl.mod` TOML document enables the built-in `work` pack.
#[must_use]
pub fn manifest_enables_work_pack(kcl_mod_toml: &str) -> bool {
    toml::from_str::<crate::layout::KclManifest>(kcl_mod_toml)
        .ok()
        .and_then(|manifest| manifest.enabled_packs().ok())
        .is_some_and(|packs| packs.contains(&PackId::Work))
}

/// Return `true` iff `source` is a syntactically valid KCL module containing **only** imports and
/// top-level `packs.work` declarations (`work.Item`, `work.Milestone`, or base-committed
/// `.ael/ext/*.k` subclasses thereof), with zero core entities, bindings, schema definitions, or
/// nested non-work schema instantiations.
#[must_use]
pub fn is_pure_work_pack_kcl_source(
    filename: &str,
    source: &str,
    base_ext_sources: &[(String, String)],
) -> bool {
    let mut ext_modules = Vec::with_capacity(base_ext_sources.len());
    for (ext_name, ext_src) in base_ext_sources {
        #[expect(
            clippy::arc_with_non_send_sync,
            reason = "kcl_parser::parse_file_with_global_session requires ParseSessionRef"
        )]
        let sess = std::sync::Arc::new(kcl_parser::ParseSession::default());
        let Ok(module) = kcl_parser::parse_file_with_global_session(
            sess.clone(),
            ext_name,
            Some(ext_src.clone()),
        ) else {
            continue;
        };
        let has_errors = !sess.1.read().diagnostics.is_empty()
            || sess.0.diag_handler.has_errors().unwrap_or(false);
        if !has_errors {
            ext_modules.push(ParsedModule {
                path: std::path::PathBuf::from(ext_name),
                module,
            });
        }
    }
    let hierarchy = SchemaHierarchy::from_modules(&ext_modules);

    #[expect(
        clippy::arc_with_non_send_sync,
        reason = "kcl_parser::parse_file_with_global_session requires ParseSessionRef"
    )]
    let sess = std::sync::Arc::new(kcl_parser::ParseSession::default());
    let Ok(module) =
        kcl_parser::parse_file_with_global_session(sess.clone(), filename, Some(source.to_owned()))
    else {
        return false;
    };
    let has_errors =
        !sess.1.read().diagnostics.is_empty() || sess.0.diag_handler.has_errors().unwrap_or(false);
    if has_errors {
        return false;
    }

    for stmt in &module.body {
        let schema_expr = match &stmt.node {
            Stmt::Import(_) => continue,
            Stmt::Expr(expr_stmt) => {
                if expr_stmt.exprs.len() != 1 {
                    return false;
                }
                match &expr_stmt.exprs[0].node {
                    Expr::Schema(s) => s,
                    _ => return false,
                }
            }
            Stmt::Assign(assign) => match &assign.value.node {
                Expr::Schema(s) => s,
                _ => return false,
            },
            Stmt::Unification(unif) => &unif.value.node,
            _ => return false,
        };

        let name = schema_expr.name.node.get_name();
        if !matches!(
            hierarchy.resolve_pack_base(&name),
            Some((PackId::Work, "work.Item" | "work.Milestone"))
        ) {
            return false;
        }
        if schema_expr_contains_forbidden_nested_schema(&hierarchy, schema_expr) {
            return false;
        }
    }
    true
}

fn schema_expr_contains_forbidden_nested_schema(
    hierarchy: &SchemaHierarchy,
    schema_expr: &SchemaExpr,
) -> bool {
    for arg in &schema_expr.args {
        if expr_contains_forbidden_schema(hierarchy, &arg.node) {
            return true;
        }
    }
    for kw in &schema_expr.kwargs {
        if let Some(val) = &kw.node.value
            && expr_contains_forbidden_schema(hierarchy, &val.node)
        {
            return true;
        }
    }
    expr_contains_forbidden_schema(hierarchy, &schema_expr.config.node)
}

fn expr_contains_forbidden_schema(hierarchy: &SchemaHierarchy, expr: &Expr) -> bool {
    match expr {
        Expr::Schema(s) => {
            let name = s.name.node.get_name();
            let leaf = name.rsplit('.').next().unwrap_or(&name);
            let allowed_nested_ref =
                matches!(leaf, "Ref" | "MilestoneRef" | "ItemRef") || name.ends_with("Ref");
            if !allowed_nested_ref
                && (hierarchy.resolve(&name).is_some()
                    || matches!(
                        hierarchy.resolve_pack_base(&name),
                        Some((PackId::Security, _))
                    )
                    || name == "impl.Bind"
                    || name == "change.Change"
                    || name.ends_with(".Bind")
                    || name.ends_with(".Change"))
            {
                return true;
            }
            schema_expr_contains_forbidden_nested_schema(hierarchy, s)
        }
        Expr::Config(cfg) => cfg.items.iter().any(|item| {
            item.node
                .key
                .as_ref()
                .is_some_and(|k| expr_contains_forbidden_schema(hierarchy, &k.node))
                || expr_contains_forbidden_schema(hierarchy, &item.node.value.node)
        }),
        Expr::List(list) => list
            .elts
            .iter()
            .any(|e| expr_contains_forbidden_schema(hierarchy, &e.node)),
        Expr::ListComp(comp) => {
            expr_contains_forbidden_schema(hierarchy, &comp.elt.node)
                || comp
                    .generators
                    .iter()
                    .any(|g| expr_contains_forbidden_schema(hierarchy, &g.node.iter.node))
        }
        Expr::Call(call) => {
            expr_contains_forbidden_schema(hierarchy, &call.func.node)
                || call
                    .args
                    .iter()
                    .any(|a| expr_contains_forbidden_schema(hierarchy, &a.node))
                || call.keywords.iter().any(|kw| {
                    kw.node
                        .value
                        .as_ref()
                        .is_some_and(|v| expr_contains_forbidden_schema(hierarchy, &v.node))
                })
        }
        Expr::If(if_expr) => {
            expr_contains_forbidden_schema(hierarchy, &if_expr.cond.node)
                || expr_contains_forbidden_schema(hierarchy, &if_expr.body.node)
                || expr_contains_forbidden_schema(hierarchy, &if_expr.orelse.node)
        }
        Expr::Paren(p) => expr_contains_forbidden_schema(hierarchy, &p.expr.node),
        Expr::Binary(b) => {
            expr_contains_forbidden_schema(hierarchy, &b.left.node)
                || expr_contains_forbidden_schema(hierarchy, &b.right.node)
        }
        Expr::Unary(u) => expr_contains_forbidden_schema(hierarchy, &u.operand.node),
        Expr::Lambda(lam) => lam.body.iter().any(|stmt| match &stmt.node {
            Stmt::Expr(e) => e
                .exprs
                .iter()
                .any(|x| expr_contains_forbidden_schema(hierarchy, &x.node)),
            _ => true,
        }),
        _ => false,
    }
}
