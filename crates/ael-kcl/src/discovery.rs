//! Pass-1 KCL AST declaration scanner, module-qualified extension schema hierarchy resolver,
//! static `id` collision detection, and authored guardrails.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ael_model::{Diagnostic, EntityId, EntityKey, EntityKind, PackId, Rule, SourceLoc};
use kcl_ast::ast::{
    AssignStmt, BasicType, CallExpr, ConfigEntry, ConfigExpr, ConfigIfEntryExpr, Expr, Keyword,
    NodeRef, SchemaAttr, SchemaExpr, SchemaStmt, Stmt, Type, UnificationStmt,
};
use kcl_ast::walker::MutSelfWalker;

use crate::binds::{BindIndex, ModuleScope, detached_binds, disabled_pack_imports};
use crate::edge_args::{callee_name, config_key};
use crate::layout::ParsedModule;

/// Resolved target of an `import` statement inside one parsed module.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ImportTarget {
    Ael,
    AelChange,
    LocalPkg(PathBuf),
    Other,
}

/// Qualified identity of a schema declaration or base ontology schema.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum SchemaTarget {
    Ael(String),
    AelChange(String),
    Local { file: PathBuf, name: String },
}

/// Metadata recorded for one `schema Name(Parent):` statement in a parsed module.
#[derive(Debug, Clone)]
struct SchemaDecl {
    parent: Option<SchemaTarget>,
    seals_id: bool,
}

/// Inheritance index mapping repo-local extension schemas (from `.ael/ext/*.k` or local files)
/// to their parent schemas using module-qualified identity so unrelated schemas with the same name
/// (e.g. a local `schema Regime:`) never collide with `ael.*` schemas.
#[derive(Debug, Clone, Default)]
pub struct SchemaHierarchy {
    /// Declared schemas keyed by `(source_file, schema_name)`.
    schemas: BTreeMap<(PathBuf, String), SchemaDecl>,
    /// Lookup index from `(pkg_dir, schema_name)` to the declaring file within that package.
    pkg_schemas: BTreeMap<(PathBuf, String), PathBuf>,
    /// Per-file import alias table.
    imports: BTreeMap<PathBuf, BTreeMap<String, ImportTarget>>,
}

impl SchemaHierarchy {
    /// Collect every `schema` declaration across parsed KCL modules, resolving local package
    /// imports against `ael_dir` when provided.
    #[must_use]
    pub(crate) fn from_workspace_modules(ael_dir: Option<&Path>, modules: &[ParsedModule]) -> Self {
        let mut imports: BTreeMap<PathBuf, BTreeMap<String, ImportTarget>> = BTreeMap::new();
        let mut pkg_schemas: BTreeMap<(PathBuf, String), PathBuf> = BTreeMap::new();
        let mut raw_decls: Vec<(PathBuf, String, Option<String>, bool)> = Vec::new();

        for parsed in modules {
            let pkg_dir = parsed
                .path
                .parent()
                .map_or_else(PathBuf::new, Path::to_path_buf);
            let mut file_imports = BTreeMap::new();
            for stmt in &parsed.module.body {
                match &stmt.node {
                    Stmt::Import(import) => {
                        let path = import.path.node.as_str();
                        let alias = import
                            .asname
                            .as_ref()
                            .map_or_else(
                                || path.rsplit('.').next().unwrap_or(path),
                                |name| name.node.as_str(),
                            )
                            .to_owned();
                        let target = match path {
                            "ael" => ImportTarget::Ael,
                            "ael.change" => ImportTarget::AelChange,
                            _ if path == "ael.ref" || path == "ael.impl" => ImportTarget::Other,
                            _ if ael_dir.is_some() && !path.starts_with("packs.") => {
                                let root = ael_dir.unwrap();
                                let candidate = path
                                    .split('.')
                                    .fold(root.to_path_buf(), |acc, seg| acc.join(seg));
                                if candidate.is_dir() || candidate.with_extension("k").is_file() {
                                    ImportTarget::LocalPkg(candidate)
                                } else {
                                    ImportTarget::Other
                                }
                            }
                            _ => ImportTarget::Other,
                        };
                        file_imports.insert(alias, target);
                    }
                    Stmt::Schema(schema_stmt) => {
                        let name = schema_stmt.name.node.clone();
                        let parent = schema_stmt
                            .parent_name
                            .as_ref()
                            .map(|ident| ident.node.get_name());
                        let seals_id = schema_seals_id(schema_stmt);
                        pkg_schemas
                            .entry((pkg_dir.clone(), name.clone()))
                            .or_insert_with(|| parsed.path.clone());
                        raw_decls.push((parsed.path.clone(), name, parent, seals_id));
                    }
                    _ => {}
                }
            }
            imports.insert(parsed.path.clone(), file_imports);
        }

        let mut hierarchy = Self {
            schemas: BTreeMap::new(),
            pkg_schemas,
            imports,
        };
        for (file, name, parent, seals_id) in raw_decls {
            let resolved_parent =
                parent.and_then(|parent_name| hierarchy.resolve_target(&file, &parent_name));
            hierarchy.schemas.insert(
                (file, name),
                SchemaDecl {
                    parent: resolved_parent,
                    seals_id,
                },
            );
        }
        hierarchy
    }

    fn resolve_target(&self, file: &Path, schema_name: &str) -> Option<SchemaTarget> {
        if let Some((module, leaf)) = schema_name.split_once('.') {
            if leaf.contains('.') {
                return None;
            }
            let target = self.imports.get(file)?.get(module)?;
            return match target {
                ImportTarget::Ael => Some(SchemaTarget::Ael(leaf.to_owned())),
                ImportTarget::AelChange => Some(SchemaTarget::AelChange(leaf.to_owned())),
                ImportTarget::LocalPkg(pkg_path) => {
                    let pkg_dir = if pkg_path.extension().is_some_and(|ext| ext == "k") {
                        pkg_path.parent()?.to_path_buf()
                    } else {
                        pkg_path.clone()
                    };
                    let target_file = self
                        .pkg_schemas
                        .get(&(pkg_dir, leaf.to_owned()))
                        .cloned()?;
                    Some(SchemaTarget::Local {
                        file: target_file,
                        name: leaf.to_owned(),
                    })
                }
                ImportTarget::Other => None,
            };
        }

        if self
            .schemas
            .contains_key(&(file.to_path_buf(), schema_name.to_owned()))
        {
            return Some(SchemaTarget::Local {
                file: file.to_path_buf(),
                name: schema_name.to_owned(),
            });
        }
        let pkg_dir = file.parent()?.to_path_buf();
        if let Some(target_file) = self
            .pkg_schemas
            .get(&(pkg_dir, schema_name.to_owned()))
            .cloned()
        {
            return Some(SchemaTarget::Local {
                file: target_file,
                name: schema_name.to_owned(),
            });
        }
        // Fallback for bare core references without an explicit import (only when no local schema
        // shadows the name).
        None
    }

    fn walk_ancestors<T>(
        &self,
        start: SchemaTarget,
        mut matcher: impl FnMut(&SchemaTarget) -> Option<T>,
    ) -> Option<T> {
        let mut cur = start;
        let mut visited = BTreeSet::new();
        while visited.insert(cur.clone()) {
            if let Some(found) = matcher(&cur) {
                return Some(found);
            }
            match cur {
                SchemaTarget::Local { file, name } => {
                    let Some(decl) = self.schemas.get(&(file, name)) else {
                        break;
                    };
                    let Some(parent) = decl.parent.clone() else {
                        break;
                    };
                    cur = parent;
                }
                SchemaTarget::Ael(_) | SchemaTarget::AelChange(_) => break,
            }
        }
        None
    }

    fn resolve_via_in<T>(
        &self,
        file: &Path,
        schema_name: &str,
        matcher: impl FnMut(&SchemaTarget) -> Option<T>,
    ) -> Option<T> {
        let target = self.resolve_target(file, schema_name)?;
        self.walk_ancestors(target, matcher)
    }

    /// Resolve `schema_name` referenced from `file` to its core [`EntityKind`].
    #[must_use]
    pub(crate) fn resolve_in(&self, file: &Path, schema_name: &str) -> Option<EntityKind> {
        self.resolve_via_in(file, schema_name, |target| match target {
            SchemaTarget::Ael(name) => EntityKind::from_schema_name(name),
            _ => None,
        })
    }

    /// True when `schema_name` referenced from `file` is a core entity schema (or `ael.Extern`)
    /// or an authored subclass that takes constructor arguments to seal its `id`.
    #[must_use]
    pub(crate) fn seals_id_in(&self, file: &Path, schema_name: &str) -> bool {
        let Some(target) = self.resolve_target(file, schema_name) else {
            return false;
        };
        match target {
            SchemaTarget::Ael(name) => EntityKind::from_schema_name(&name).is_some(),
            SchemaTarget::AelChange(_) => false,
            SchemaTarget::Local { file, name } => {
                let Some(decl) = self.schemas.get(&(file.clone(), name.clone())) else {
                    return false;
                };
                decl.seals_id
                    && self
                        .walk_ancestors(SchemaTarget::Local { file, name }, |t| match t {
                            SchemaTarget::Ael(n) => EntityKind::from_schema_name(n),
                            _ => None,
                        })
                        .is_some()
            }
        }
    }

    /// Resolve `schema_name` referenced from `file` to its Context kind (`System` or `Term`).
    #[must_use]
    pub(crate) fn resolve_context_in(&self, file: &Path, schema_name: &str) -> Option<ContextKind> {
        self.resolve_via_in(file, schema_name, |target| match target {
            SchemaTarget::Ael(name) => ContextKind::from_schema_name(name),
            _ => None,
        })
    }

    fn is_change_in(&self, file: &Path, schema_name: &str) -> bool {
        self.resolve_via_in(file, schema_name, |target| match target {
            SchemaTarget::AelChange(name) if name == "Change" => Some(()),
            _ => None,
        })
        .is_some()
    }

    fn is_ael_regime(&self, target: SchemaTarget) -> bool {
        self.walk_ancestors(target, |t| match t {
            SchemaTarget::Ael(name) if name == "Regime" => Some(()),
            _ => None,
        })
        .is_some()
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
                    let Some(kind) = self.resolve_context_in(&parsed.path, &name) else {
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
        let mut out = Vec::new();
        for parsed in modules {
            for stmt in &parsed.module.body {
                for (schema_expr, line) in stmt_schema_exprs(&stmt.node) {
                    let name = schema_expr.name.node.get_name();
                    if !self.is_change_in(&parsed.path, &name) {
                        continue;
                    }
                    let mut waiver_spans = Vec::new();
                    collect_config_waiver_spans(&schema_expr.config.node, &mut waiver_spans);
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
    /// declaration order. Private `_`-prefixed attributes are excluded.
    #[must_use]
    pub(crate) fn discover_regime_fields(&self, modules: &[ParsedModule]) -> Vec<RegimeField> {
        let mut out = Vec::new();
        for parsed in modules {
            for stmt in &parsed.module.body {
                let Stmt::Schema(schema) = &stmt.node else {
                    continue;
                };
                let Some(parent) = &schema.parent_name else {
                    continue;
                };
                let Some(parent_target) = self.resolve_target(&parsed.path, &parent.node.get_name())
                else {
                    continue;
                };
                if !self.is_ael_regime(parent_target) {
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
                    let Some(kind) = self.resolve_in(&parsed.path, &name) else {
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

    /// Reject any authored schema attribute, config entry, or keyword argument whose name starts
    /// with `__ael_`. Returns the files containing violations.
    pub(crate) fn check_reserved_ael_names(
        modules: &[ParsedModule],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> BTreeSet<PathBuf> {
        let mut files = BTreeSet::new();
        for parsed in modules {
            let mut walker = ReservedNameWalker {
                file: &parsed.path,
                in_schema: false,
                diagnostics: Vec::new(),
            };
            walker.walk_module(&parsed.module);
            if !walker.diagnostics.is_empty() {
                files.insert(parsed.path.clone());
                diagnostics.extend(walker.diagnostics);
            }
        }
        files
    }

    /// Reject direct `id = ...` entries inside config blocks (including `if` branches) of
    /// arg-taking entity `SchemaExpr`s at the exact `id = ...` line. Zero-arg extension schemas
    /// may still set `id = ...`. Returns the files containing violations.
    pub(crate) fn check_id_overrides(
        &self,
        modules: &[ParsedModule],
        diagnostics: &mut Vec<Diagnostic>,
    ) -> BTreeSet<PathBuf> {
        let mut files = BTreeSet::new();
        for parsed in modules {
            let mut walker = IdOverrideWalker {
                file: &parsed.path,
                hierarchy: self,
                diagnostics: Vec::new(),
            };
            walker.walk_module(&parsed.module);
            if !walker.diagnostics.is_empty() {
                files.insert(parsed.path.clone());
                diagnostics.extend(walker.diagnostics);
            }
        }
        files
    }

    /// Return the set of local package directories (under `ael_dir`) whose `.k` files transitively
    /// import any module under `failed_ext_files` (typically `.ael/ext/`).
    pub(crate) fn files_importing_ext(
        &self,
        modules: &[ParsedModule],
        failed_ext: bool,
        ael_dir: &Path,
    ) -> BTreeSet<PathBuf> {
        if !failed_ext {
            return BTreeSet::new();
        }
        let ext_dir = ael_dir.join("ext");
        modules
            .iter()
            .filter(|parsed| {
                self.imports.get(&parsed.path).is_some_and(|map| {
                    map.values().any(|target| match target {
                        ImportTarget::LocalPkg(pkg) => pkg == &ext_dir || pkg.starts_with(&ext_dir),
                        _ => false,
                    })
                })
            })
            .map(|parsed| parsed.path.clone())
            .collect()
    }
}

/// True when a `schema` statement takes constructor arguments that determine its `id`:
/// either it binds `id = <expr>` in its body with non-empty args, or it takes a single `str` arg.
pub(crate) fn schema_seals_id(schema_stmt: &SchemaStmt) -> bool {
    let args = schema_stmt
        .args
        .as_ref()
        .map_or(&[][..], |a| a.node.args.as_slice());
    if args.is_empty() {
        return false;
    }
    schema_body_id_expr(schema_stmt).is_some() || single_str_ctor_arg(schema_stmt).is_some()
}

/// Extract a non-self-referential `id = <expr>` RHS from the top-level body of a `SchemaStmt`.
pub(crate) fn schema_body_id_expr(schema_stmt: &SchemaStmt) -> Option<&NodeRef<Expr>> {
    for member in &schema_stmt.body {
        match &member.node {
            Stmt::Assign(assign) => {
                if let [target] = assign.targets.as_slice()
                    && target.node.get_name() == "id"
                    && target.node.paths.is_empty()
                    && !expr_references_ident(&assign.value.node, "id")
                {
                    return Some(&assign.value);
                }
            }
            Stmt::SchemaAttr(attr) => {
                if attr.name.node == "id"
                    && let Some(value) = &attr.value
                    && !expr_references_ident(&value.node, "id")
                {
                    return Some(value);
                }
            }
            _ => {}
        }
    }
    None
}

fn expr_references_ident(expr: &Expr, name: &str) -> bool {
    struct Finder<'a> {
        name: &'a str,
        found: bool,
    }
    impl MutSelfWalker for Finder<'_> {
        fn walk_identifier(&mut self, ident: &kcl_ast::ast::Identifier) {
            if ident.names.len() == 1 && ident.names[0].node == self.name {
                self.found = true;
            }
        }
    }
    let mut finder = Finder { name, found: false };
    finder.walk_expr(expr);
    finder.found
}

/// True when a `SchemaStmt` has a single constructor parameter typed as `str`.
pub(crate) fn single_str_ctor_arg(schema_stmt: &SchemaStmt) -> Option<String> {
    let args = schema_stmt.args.as_ref()?;
    let [arg] = args.node.args.as_slice() else {
        return None;
    };
    let [ty] = args.node.ty_list.as_slice() else {
        return None;
    };
    let is_str = matches!(
        ty.as_ref().map(|t| &t.node),
        Some(Type::Basic(BasicType::Str))
    );
    is_str.then(|| arg.node.get_name())
}

struct ReservedNameWalker<'a> {
    file: &'a Path,
    in_schema: bool,
    diagnostics: Vec<Diagnostic>,
}

impl ReservedNameWalker<'_> {
    fn reject(&mut self, name: &str, line: u64) {
        self.diagnostics.push(
            Diagnostic::new(
                Rule::SpecSchema,
                format!("attribute `{name}` uses the reserved `__ael_` prefix"),
            )
            .with_loc(Some(SourceLoc {
                file: self.file.to_path_buf(),
                line,
            })),
        );
    }

    fn walk_entries(&mut self, items: &[NodeRef<ConfigEntry>]) {
        for entry in items {
            if let Some(key) = config_key(&entry.node)
                && key.starts_with("__ael_")
            {
                let line = entry
                    .node
                    .key
                    .as_ref()
                    .map_or(entry.node.value.line, |k| k.line);
                self.reject(&key, line);
            }
            self.walk_expr(&entry.node.value.node);
        }
    }
}

impl MutSelfWalker for ReservedNameWalker<'_> {
    fn walk_schema_stmt(&mut self, schema_stmt: &SchemaStmt) {
        let outer = std::mem::replace(&mut self.in_schema, true);
        if let Some(args) = &schema_stmt.args {
            for arg in &args.node.args {
                let name = arg.node.get_name();
                if name.starts_with("__ael_") {
                    self.reject(&name, arg.line);
                }
            }
        }
        for stmt in &schema_stmt.body {
            self.walk_stmt(&stmt.node);
        }
        for check in &schema_stmt.checks {
            self.walk_check_expr(&check.node);
        }
        self.in_schema = outer;
    }

    fn walk_assign_stmt(&mut self, assign_stmt: &AssignStmt) {
        if self.in_schema {
            for target in &assign_stmt.targets {
                let name = target.node.get_name();
                if name.starts_with("__ael_") {
                    self.reject(name, target.line);
                }
            }
        }
        self.walk_expr(&assign_stmt.value.node);
    }

    fn walk_unification_stmt(&mut self, unif_stmt: &UnificationStmt) {
        if self.in_schema {
            let name = unif_stmt.target.node.get_name();
            if name.starts_with("__ael_") {
                self.reject(&name, unif_stmt.target.line);
            }
        }
        self.walk_schema_expr(&unif_stmt.value.node);
    }

    fn walk_schema_attr(&mut self, attr: &SchemaAttr) {
        if attr.name.node.starts_with("__ael_") {
            self.reject(&attr.name.node, attr.name.line);
        }
        if let Some(value) = &attr.value {
            self.walk_expr(&value.node);
        }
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

    fn walk_keyword(&mut self, keyword: &Keyword) {
        let name = keyword.arg.node.get_name();
        if name.starts_with("__ael_") {
            self.reject(&name, keyword.arg.line);
        }
        if let Some(value) = &keyword.value {
            self.walk_expr(&value.node);
        }
    }
}

struct IdOverrideWalker<'a> {
    file: &'a Path,
    hierarchy: &'a SchemaHierarchy,
    diagnostics: Vec<Diagnostic>,
}

impl IdOverrideWalker<'_> {
    fn check_config_entries(&mut self, schema_name: &str, items: &[NodeRef<ConfigEntry>]) {
        for item in items {
            if config_key(&item.node).as_deref() == Some("id") {
                let line = item
                    .node
                    .key
                    .as_ref()
                    .map_or(item.node.value.line, |k| k.line);
                self.diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecSchema,
                        format!(
                            "cannot override `id` on `{schema_name}`: its constructor arguments determine `id`"
                        ),
                    )
                    .with_loc(Some(SourceLoc {
                        file: self.file.to_path_buf(),
                        line,
                    })),
                );
            } else if let Expr::ConfigIfEntry(if_entry) = &item.node.value.node {
                self.check_config_if_entry(schema_name, if_entry);
            }
        }
    }

    fn check_config_if_entry(&mut self, schema_name: &str, if_entry: &ConfigIfEntryExpr) {
        self.check_config_entries(schema_name, &if_entry.items);
        if let Some(orelse) = &if_entry.orelse {
            match &orelse.node {
                Expr::Config(cfg) => self.check_config_entries(schema_name, &cfg.items),
                Expr::ConfigIfEntry(nested) => self.check_config_if_entry(schema_name, nested),
                _ => {}
            }
        }
    }
}

impl MutSelfWalker for IdOverrideWalker<'_> {
    fn walk_schema_expr(&mut self, schema_expr: &SchemaExpr) {
        let name = schema_expr.name.node.get_name();
        if self.hierarchy.seals_id_in(self.file, &name)
            && let Expr::Config(cfg) = &schema_expr.config.node
        {
            self.check_config_entries(&name, &cfg.items);
        }
        for arg in &schema_expr.args {
            self.walk_expr(&arg.node);
        }
        for kw in &schema_expr.kwargs {
            self.walk_keyword(&kw.node);
        }
        self.walk_expr(&schema_expr.config.node);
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
        if config_key(&item.node).as_deref() == Some(key_name) {
            return Some(&item.node.value.node);
        }
    }
    None
}

fn collect_config_waiver_spans(expr: &Expr, out: &mut Vec<(u64, u64)>) {
    match expr {
        Expr::Config(cfg) => collect_waiver_entries(&cfg.items, out),
        Expr::ConfigIfEntry(if_entry) => {
            collect_waiver_entries(&if_entry.items, out);
            if let Some(orelse) = &if_entry.orelse {
                collect_config_waiver_spans(&orelse.node, out);
            }
        }
        _ => {}
    }
}

fn collect_waiver_entries(items: &[NodeRef<ConfigEntry>], out: &mut Vec<(u64, u64)>) {
    for item in items {
        if config_key(&item.node).as_deref() == Some("waivers") {
            collect_waiver_list_spans(&item.node.value.node, out);
        } else if let Expr::ConfigIfEntry(if_entry) = &item.node.value.node {
            collect_waiver_entries(&if_entry.items, out);
            if let Some(orelse) = &if_entry.orelse {
                collect_config_waiver_spans(&orelse.node, out);
            }
        }
    }
}

fn collect_waiver_list_spans(expr: &Expr, out: &mut Vec<(u64, u64)>) {
    match expr {
        Expr::List(list) => {
            for item in &list.elts {
                match &item.node {
                    Expr::ListIfItem(if_item) => {
                        for nested in &if_item.exprs {
                            out.push((nested.line, nested.end_line.max(nested.line)));
                        }
                        if let Some(orelse) = &if_item.orelse {
                            collect_waiver_list_spans(&orelse.node, out);
                        }
                    }
                    _ => out.push((item.line, item.end_line.max(item.line))),
                }
            }
        }
        Expr::Paren(paren) => collect_waiver_list_spans(&paren.expr.node, out),
        _ => {}
    }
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
