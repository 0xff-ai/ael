//! Pass-1 KCL AST declaration scanner, module-qualified extension schema hierarchy resolver,
//! static `id` collision detection, and authored guardrails.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use ael_model::{Diagnostic, EntityId, EntityKey, EntityKind, PackId, Rule, SourceLoc};
use kcl_ast::ast::{
    AssignStmt, CallExpr, ConfigEntry, ConfigExpr, ConfigIfEntryExpr, DictComp, Expr, Keyword,
    NodeRef, SchemaAttr, SchemaExpr, SchemaStmt, Stmt, UnificationStmt,
};
use kcl_ast::walker::MutSelfWalker;

use crate::binds::{
    BindIndex, ModuleScope, detached_binds, disabled_pack_imports, lowercase_impl_anchors,
};
use crate::edge_args::{callee_name, config_key, visit_config_key};
use crate::isolation::KclImportPath;
use crate::layout::ParsedModule;

/// Resolved target of an `import` statement inside one parsed module.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ImportTarget {
    Ael,
    AelChange,
    LocalDir(PathBuf),
    LocalFile(PathBuf),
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
    has_args: bool,
}

/// Inheritance index mapping repo-local extension schemas (from `.ael/ext/*.k` or local files)
/// to their parent schemas using module-qualified identity so unrelated schemas with the same name
/// (e.g. a local `schema Regime:`) never collide with `ael.*` schemas.
#[derive(Debug, Clone, Default)]
pub(crate) struct SchemaHierarchy {
    /// Declared schemas keyed by `(source_file, schema_name)`.
    schemas: BTreeMap<(PathBuf, String), SchemaDecl>,
    /// Lookup index from `(pkg_dir, schema_name)` to the declaring file within that package.
    pkg_schemas: BTreeMap<(PathBuf, String), PathBuf>,
    /// Per-file import alias table.
    imports: BTreeMap<PathBuf, BTreeMap<String, ImportTarget>>,
}

impl SchemaHierarchy {
    /// Collect every `schema` declaration across parsed KCL modules, resolving local package
    /// imports against `ael_dir`.
    #[must_use]
    pub(crate) fn from_workspace_modules<'a>(
        ael_dir: &Path,
        modules: impl IntoIterator<Item = &'a ParsedModule>,
    ) -> Self {
        let mut imports: BTreeMap<PathBuf, BTreeMap<String, ImportTarget>> = BTreeMap::new();
        let mut pkg_schemas: BTreeMap<(PathBuf, String), PathBuf> = BTreeMap::new();
        let mut raw_decls: Vec<(PathBuf, String, Option<String>, bool)> = Vec::new();

        for parsed in modules {
            let pkg_dir = parsed
                .path
                .parent()
                .map_or_else(PathBuf::new, Path::to_path_buf);
            let rel = parsed.path.strip_prefix(ael_dir).unwrap_or(&parsed.path);
            let file_dir: Vec<String> = rel
                .parent()
                .into_iter()
                .flat_map(Path::components)
                .filter_map(|c| match c {
                    Component::Normal(s) => s.to_str().map(str::to_owned),
                    _ => None,
                })
                .collect();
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
                            "ael.ref" | "ael.impl" => ImportTarget::Other,
                            _ if !path.starts_with("packs.") => KclImportPath::new(path)
                                .resolve_internal(&file_dir)
                                .map_or(ImportTarget::Other, |segs| {
                                    let candidate = segs
                                        .iter()
                                        .fold(ael_dir.to_path_buf(), |acc, seg| acc.join(seg));
                                    let k_file = candidate.with_extension("k");
                                    if candidate.is_dir() {
                                        ImportTarget::LocalDir(candidate)
                                    } else if k_file.is_file() {
                                        ImportTarget::LocalFile(k_file)
                                    } else {
                                        ImportTarget::Other
                                    }
                                }),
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
                        let has_args = schema_has_args(schema_stmt);
                        if !name.starts_with('_') {
                            pkg_schemas
                                .entry((pkg_dir.clone(), name.clone()))
                                .or_insert_with(|| parsed.path.clone());
                        }
                        raw_decls.push((parsed.path.clone(), name, parent, has_args));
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
        // Pre-populate all declared schemas so forward same-file references resolve locally
        // before falling back to package-level schemas.
        for (file, name, _, has_args) in &raw_decls {
            hierarchy.schemas.insert(
                (file.clone(), name.clone()),
                SchemaDecl {
                    parent: None,
                    has_args: *has_args,
                },
            );
        }
        for (file, name, parent, _) in raw_decls {
            let resolved_parent =
                parent.and_then(|parent_name| hierarchy.resolve_target(&file, &parent_name));
            if let Some(decl) = hierarchy.schemas.get_mut(&(file, name)) {
                decl.parent = resolved_parent;
            }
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
                ImportTarget::LocalDir(pkg_dir) => {
                    let target_file = self
                        .pkg_schemas
                        .get(&(pkg_dir.clone(), leaf.to_owned()))
                        .cloned()?;
                    Some(SchemaTarget::Local {
                        file: target_file,
                        name: leaf.to_owned(),
                    })
                }
                ImportTarget::LocalFile(target_file) => {
                    if leaf.starts_with('_')
                        || !self
                            .schemas
                            .contains_key(&(target_file.clone(), leaf.to_owned()))
                    {
                        return None;
                    }
                    Some(SchemaTarget::Local {
                        file: target_file.clone(),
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
        self.pkg_schemas
            .get(&(pkg_dir, schema_name.to_owned()))
            .cloned()
            .map(|target_file| SchemaTarget::Local {
                file: target_file,
                name: schema_name.to_owned(),
            })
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
                self.schemas
                    .get(&(file.clone(), name.clone()))
                    .is_some_and(|decl| decl.has_args)
                    && self
                        .walk_ancestors(SchemaTarget::Local { file, name }, |t| match t {
                            SchemaTarget::Ael(n) => EntityKind::from_schema_name(n),
                            _ => None,
                        })
                        .is_some()
            }
        }
    }

    fn is_core_entity_in(&self, file: &Path, schema_name: &str) -> bool {
        matches!(
            self.resolve_target(file, schema_name),
            Some(SchemaTarget::Ael(name)) if EntityKind::from_schema_name(&name).is_some()
        )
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

    fn is_regime_in(&self, file: &Path, schema_name: &str) -> bool {
        self.resolve_via_in(file, schema_name, |target| match target {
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
                    visit_config_key(&schema_expr.config.node, "waivers", &mut |entry| {
                        collect_waiver_list_spans(&entry.value.node, &mut waiver_spans);
                    });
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
                if !self.is_regime_in(&parsed.path, &parent.node.get_name()) {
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
            found.extend(lowercase_impl_anchors(parsed));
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

    /// Return the subset of `modules` that directly import a package under `.ael/ext/`.
    pub(crate) fn files_importing_ext(
        &self,
        modules: &[ParsedModule],
        ael_dir: &Path,
    ) -> BTreeSet<PathBuf> {
        let ext_dir = ael_dir.join("ext");
        modules
            .iter()
            .filter(|parsed| {
                self.imports.get(&parsed.path).is_some_and(|map| {
                    map.values().any(|target| match target {
                        ImportTarget::LocalDir(p) | ImportTarget::LocalFile(p) => {
                            p.starts_with(&ext_dir)
                        }
                        _ => false,
                    })
                })
            })
            .map(|parsed| parsed.path.clone())
            .collect()
    }

    /// True when `alias` in `file` resolves to a local `.ael/` directory or file import.
    pub(crate) fn is_local_import(&self, file: &Path, alias: &str) -> bool {
        matches!(
            self.imports.get(file).and_then(|map| map.get(alias)),
            Some(ImportTarget::LocalDir(_) | ImportTarget::LocalFile(_))
        )
    }
}

/// True when a `schema` statement declares constructor arguments.
pub(crate) fn schema_has_args(schema_stmt: &SchemaStmt) -> bool {
    schema_stmt
        .args
        .as_ref()
        .is_some_and(|args| !args.node.args.is_empty())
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

    fn walk_entry(&mut self, entry: &ConfigEntry) {
        if let Some(key) = config_key(entry)
            && key.starts_with("__ael_")
        {
            let line = entry.key.as_ref().map_or(entry.value.line, |k| k.line);
            self.reject(&key, line);
        }
        self.walk_expr(&entry.value.node);
    }

    fn walk_entries(&mut self, items: &[NodeRef<ConfigEntry>]) {
        for entry in items {
            self.walk_entry(&entry.node);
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

    fn walk_dict_comp(&mut self, dict_comp: &DictComp) {
        self.walk_entry(&dict_comp.entry);
        for generator in &dict_comp.generators {
            self.walk_comp_clause(&generator.node);
        }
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

impl MutSelfWalker for IdOverrideWalker<'_> {
    fn walk_schema_expr(&mut self, schema_expr: &SchemaExpr) {
        let name = schema_expr.name.node.get_name();
        let has_id_arg = !schema_expr.args.is_empty()
            || schema_expr
                .kwargs
                .iter()
                .any(|kw| kw.node.arg.node.get_name() == "_id");
        if self.hierarchy.is_core_entity_in(self.file, &name) && !has_id_arg {
            self.diagnostics.push(
                Diagnostic::new(
                    Rule::SpecSchema,
                    format!("`{name}` requires an entity id constructor argument"),
                )
                .with_loc(Some(SourceLoc {
                    file: self.file.to_path_buf(),
                    line: schema_expr.name.line,
                })),
            );
        }
        if self.hierarchy.seals_id_in(self.file, &name) {
            visit_config_key(&schema_expr.config.node, "id", &mut |entry| {
                let line = entry.key.as_ref().map_or(entry.value.line, |k| k.line);
                self.diagnostics.push(
                    Diagnostic::new(
                        Rule::SpecSchema,
                        format!(
                            "cannot override `id` on `{name}`: its constructor arguments determine `id`"
                        ),
                    )
                    .with_loc(Some(SourceLoc {
                        file: self.file.to_path_buf(),
                        line,
                    })),
                );
            });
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
pub(crate) struct DiscoveredEntity {
    pub(crate) key: EntityKey,
    pub(crate) loc: SourceLoc,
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

fn collect_waiver_list_spans(expr: &Expr, out: &mut Vec<(u64, u64)>) {
    match expr {
        Expr::List(list) => {
            for item in &list.elts {
                match &item.node {
                    Expr::ListIfItem(_) => collect_waiver_list_spans(&item.node, out),
                    _ => out.push((item.line, item.end_line.max(item.line))),
                }
            }
        }
        Expr::ListIfItem(if_item) => {
            for nested in &if_item.exprs {
                out.push((nested.line, nested.end_line.max(nested.line)));
            }
            if let Some(orelse) = &if_item.orelse {
                collect_waiver_list_spans(&orelse.node, out);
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
