//! Pass-1 KCL AST declaration scanner, extension schema hierarchy resolver,
//! and static `id` collision detection.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ael_model::{Diagnostic, EntityId, EntityKey, EntityKind, Rule, SourceLoc};
use kcl_ast::ast::{CallExpr, ConfigExpr, Expr, SchemaExpr, Stmt};
use kcl_ast::walker::MutSelfWalker;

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
                for (schema_expr, line) in stmt_schema_exprs(&stmt.node) {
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
        }

        out.sort_by(|a, b| a.key.cmp(&b.key));

        out
    }

    /// Locate the entity expressions whose id is only known after evaluation, such as those in a
    /// comprehension or lambda.
    #[must_use]
    pub(crate) fn discover_generators(
        &self,
        modules: &[ParsedModule],
        live_files: &[PathBuf],
    ) -> GeneratorLocs {
        let mut locs = GeneratorLocs::default();
        for parsed in modules {
            let mut walker = GeneratorWalker {
                hierarchy: self,
                found: Vec::new(),
            };
            walker.walk_module(&parsed.module);
            let dir = live_files
                .contains(&parsed.path)
                .then(|| parsed.path.parent().map(Path::to_path_buf))
                .flatten();
            for (kind, line) in walker.found {
                locs.0
                    .entry((dir.clone(), kind))
                    .or_default()
                    .push(SourceLoc {
                        file: parsed.path.clone(),
                        line,
                    });
            }
        }
        locs
    }

    /// Scan parsed KCL modules for `impl.Bind(...)` and `security.Label(...)` blocks and capture
    /// their exact `(file, line)` declaration locations per target [`EntityKey`].
    #[must_use]
    pub(crate) fn discover_overlays(&self, modules: &[ParsedModule]) -> DiscoveredOverlays {
        let mut overlays = DiscoveredOverlays::default();

        for parsed in modules {
            let mut ref_vars: BTreeMap<String, EntityKey> = BTreeMap::new();
            for stmt in &parsed.module.body {
                if let Stmt::Assign(assign) = &stmt.node
                    && let Some(target_var) =
                        assign.targets.first().map(|t| t.node.get_name().to_owned())
                    && let Some(key) = extract_ref_entity_key(&assign.value.node, &ref_vars)
                {
                    ref_vars.insert(target_var, key);
                }

                for (schema_expr, line) in stmt_schema_exprs(&stmt.node) {
                    let name = schema_expr.name.node.get_name();
                    let dest = if name == "Bind" || name.ends_with(".Bind") {
                        &mut overlays.impl_binds
                    } else if (name == "Label" || name.ends_with(".Label")) && name != "impl.Label"
                    {
                        &mut overlays.security_binds
                    } else {
                        continue;
                    };
                    let target_expr = schema_expr.args.first().map(|a| &a.node).or_else(|| {
                        schema_expr.kwargs.iter().find_map(|kw| {
                            matches!(kw.node.arg.node.get_name().as_str(), "ref" | "target")
                                .then(|| kw.node.value.as_ref())
                                .flatten()
                                .map(|v| &v.node)
                        })
                    });
                    let Some(target_expr) = target_expr else {
                        continue;
                    };
                    let Some(key) = extract_ref_entity_key(target_expr, &ref_vars) else {
                        continue;
                    };
                    dest.entry(key).or_default().push(SourceLoc {
                        file: parsed.path.clone(),
                        line,
                    });
                }
            }
        }

        for map in [&mut overlays.impl_binds, &mut overlays.security_binds] {
            for locs in map.values_mut() {
                locs.sort();
                locs.dedup();
            }
        }
        overlays
    }
}

/// Entity expressions without a literal id, by kind and live directory. Those in shared modules
/// (`.ael/ext/`) have no directory, since any live directory can call them.
#[derive(Debug, Default)]
pub(crate) struct GeneratorLocs(BTreeMap<(Option<PathBuf>, EntityKind), Vec<SourceLoc>>);

impl GeneratorLocs {
    /// Return the expression that generated an entity of `kind` evaluated in `dir`, or `None` when
    /// several could have.
    pub(crate) fn locate(&self, dir: &Path, kind: EntityKind) -> Option<&SourceLoc> {
        let mut candidates = [Some(dir.to_path_buf()), None]
            .into_iter()
            .filter_map(|dir| self.0.get(&(dir, kind)))
            .flatten();
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    }
}

/// Collects entity expressions without a literal id at any depth of a module.
struct GeneratorWalker<'a> {
    hierarchy: &'a SchemaHierarchy,
    found: Vec<(EntityKind, u64)>,
}

impl MutSelfWalker for GeneratorWalker<'_> {
    fn walk_schema_expr(&mut self, schema_expr: &SchemaExpr) {
        if let Some(kind) = self.hierarchy.resolve(&schema_expr.name.node.get_name())
            && extract_entity_id(kind, schema_expr).is_none()
        {
            self.found.push((kind, schema_expr.name.line));
        }
        for arg in &schema_expr.args {
            self.walk_expr(&arg.node);
        }
        self.walk_expr(&schema_expr.config.node);
    }
}

/// Statically discovered `(file, line)` declaration locations for overlay blocks.
#[derive(Debug, Default)]
pub(crate) struct DiscoveredOverlays {
    pub(crate) impl_binds: BTreeMap<EntityKey, Vec<SourceLoc>>,
    pub(crate) security_binds: BTreeMap<EntityKey, Vec<SourceLoc>>,
}

/// Statically discovered entity metadata prior to KCL evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredEntity {
    pub key: EntityKey,
    pub loc: SourceLoc,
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
        let comp = extract_ref_entity_key(comp_expr, &BTreeMap::new())
            .filter(|key| key.kind == EntityKind::Component)?;
        let Expr::StringLit(slug_lit) = slug_expr else {
            return None;
        };
        if slug_lit.value.is_empty() {
            return None;
        }
        return Some(format!("{}::{}", comp.id, slug_lit.value));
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

fn call_string_arg(call: &CallExpr) -> Option<&str> {
    call.args
        .first()
        .and_then(|arg| match &arg.node {
            Expr::StringLit(lit) => Some(lit.value.as_str()),
            _ => None,
        })
        .or_else(|| {
            call.keywords.iter().find_map(|kw| {
                matches!(kw.node.arg.node.get_name().as_str(), "slug" | "id")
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
            let arg_slug = call_string_arg(call)?;
            if arg_slug.is_empty() {
                return None;
            }
            let scoped_kind = |attr: &str| match attr {
                "operation" => Some(EntityKind::Operation),
                "state" => Some(EntityKind::State),
                "config" => Some(EntityKind::Config),
                _ => None,
            };
            match &call.func.node {
                Expr::Selector(sel) => {
                    let attr = sel
                        .attr
                        .node
                        .names
                        .last()
                        .map(|n| n.node.as_str())
                        .unwrap_or("");
                    if let Some(kind) = scoped_kind(attr) {
                        let comp = extract_ref_entity_key(&sel.value.node, ref_vars)
                            .filter(|key| key.kind == EntityKind::Component)?;
                        let id = EntityId::try_from(format!("{}::{arg_slug}", comp.id)).ok()?;
                        Some(EntityKey::from_id(kind, id))
                    } else {
                        let kind = kind_from_ref_helper(attr)?;
                        let id = EntityId::try_from(arg_slug.to_owned()).ok()?;
                        Some(EntityKey::from_id(kind, id))
                    }
                }
                Expr::Identifier(ident) => {
                    let full = ident.get_name();
                    if let Some((prefix, attr)) = full.rsplit_once('.')
                        && let Some(kind) = scoped_kind(attr)
                        && let Some(comp) = ref_vars
                            .get(prefix)
                            .filter(|key| key.kind == EntityKind::Component)
                    {
                        let id = EntityId::try_from(format!("{}::{arg_slug}", comp.id)).ok()?;
                        return Some(EntityKey::from_id(kind, id));
                    }
                    let leaf = full.rsplit('.').next().unwrap_or(&full);
                    let kind = kind_from_ref_helper(leaf)?;
                    let id = EntityId::try_from(arg_slug.to_owned()).ok()?;
                    Some(EntityKey::from_id(kind, id))
                }
                _ => None,
            }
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

fn kind_from_ref_helper(name: &str) -> Option<EntityKind> {
    EntityKind::ALL
        .into_iter()
        .find(|kind| kind.as_str() == name)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_impl_binds_resolves_direct_scoped_alias_and_list_refs() {
        let dir = tempfile::tempdir().unwrap();
        let ael_dir = dir.path().join(".ael");
        std::fs::create_dir_all(&ael_dir).unwrap();
        std::fs::write(
            ael_dir.join("kcl.mod"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[dependencies]\nael = { path = \".gen/ael\" }\n",
        )
        .unwrap();
        std::fs::write(
            ael_dir.join("system.k"),
            r#"import ael
import ael.impl
import ael.ref

core = ref.component("core")
ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(core, "run") { title = "Run", statement = "Run." }
ael.Operation(core, "stop") { title = "Stop", statement = "Stop." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run")] }
impl.Bind(core.operation("stop")) { code = [impl.symbol("stop")] }
extra = [impl.Bind(core) { code = [impl.file("src/extra.rs")] }]
"#,
        )
        .unwrap();
        let ws = crate::load_workspace(dir.path()).unwrap();
        let comp: EntityKey = "component.core".parse().unwrap();
        let run: EntityKey = "operation.core::run".parse().unwrap();
        let stop: EntityKey = "operation.core::stop".parse().unwrap();
        let comp_lines: Vec<_> = ws.graph.impl_bindings[&comp]
            .locs
            .iter()
            .map(|l| l.line)
            .collect();
        assert_eq!(comp_lines, vec![9, 12]);
        assert_eq!(ws.graph.impl_bindings[&run].locs[0].line, 10);
        assert_eq!(ws.graph.impl_bindings[&stop].locs[0].line, 11);
    }

    #[test]
    fn discover_list_entities_and_security_label_locs() {
        let dir = tempfile::tempdir().unwrap();
        crate::init_workspace_with_ignores(
            dir.path(),
            Some("demo"),
            &[ael_model::PackId::Security],
            &[],
        )
        .unwrap();
        std::fs::write(
            dir.path().join(".ael/system.k"),
            r#"import ael
import ael.ref
import packs.security as security

components = [
    ael.Component("alpha") { title = "Alpha", statement = "Alpha." }
    ael.Component("beta") { title = "Beta", statement = "Beta." }
]
security.Label(ref.component("missing")) { privilege = "privileged" }
"#,
        )
        .unwrap();
        let ws = crate::load_workspace(dir.path()).unwrap();
        let alpha: EntityKey = "component.alpha".parse().unwrap();
        let beta: EntityKey = "component.beta".parse().unwrap();
        assert_eq!(ws.graph.entities[&alpha].loc.as_ref().unwrap().line, 6);
        assert_eq!(ws.graph.entities[&beta].loc.as_ref().unwrap().line, 7);
        let unresolved = ws
            .graph
            .diagnostics
            .iter()
            .find(|d| d.rule == Rule::SpecUnresolvedRef)
            .expect("security.Label unresolved ref");
        assert_eq!(unresolved.loc.as_ref().unwrap().line, 9);
    }
}
