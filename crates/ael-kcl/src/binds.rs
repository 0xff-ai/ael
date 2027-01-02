//! `Entity.binds`: the authored line of each `Bind` and anchor, and the checks that need the kind
//! of the entity.
//!
//! A `Bind` does not know its entity, so its KCL `check` cannot restrict a field to some kinds, and
//! KCL locates a `check` on `Entity` at the first line of the declaration. So the compiler splits
//! `binds` off the evaluated entity, checks it here, and takes the lines from the parsed source.

use std::collections::{BTreeMap, BTreeSet, VecDeque, btree_map::Entry};
use std::path::{Path, PathBuf};

use ael_model::{
    AnchorLocs, Diagnostic, EntityKey, EntityKind, ImplBinding, PackId, Rule, SecurityBinding,
    SourceLoc,
};
use anyhow::{Result, anyhow};
use kcl_ast::ast::{
    CallExpr, CompClause, ConfigEntry, ConfigExpr, ConfigIfEntryExpr, DictComp, Expr, Identifier,
    Keyword, LambdaExpr, ListComp, NodeRef, QuantExpr, SchemaAttr, SchemaExpr, SchemaStmt, Stmt,
    UnificationStmt,
};
use kcl_ast::walker::MutSelfWalker;
use serde_json::{Map, Value, json};

use crate::discovery::SchemaHierarchy;
use crate::edge_args::{callee_name, keyword, module_member, string_literal};
use crate::layout::ParsedModule;

const IMPL: &str = "impl";
const SECURITY: &str = "security";

/// Kinds of entity on which one field of a `Bind` is valid.
struct FieldTargets {
    pack: &'static str,
    field: &'static str,
    kinds: &'static [EntityKind],
    /// Whether an empty list is accepted on every kind.
    ignores_empty: bool,
}

static FIELD_TARGETS: [FieldTargets; 6] = [
    FieldTargets {
        pack: IMPL,
        field: "code",
        kinds: &[
            EntityKind::Component,
            EntityKind::Extern,
            EntityKind::Interface,
            EntityKind::State,
            EntityKind::Operation,
            EntityKind::Flow,
        ],
        ignores_empty: true,
    },
    FieldTargets {
        pack: IMPL,
        field: "gaps",
        kinds: &[
            EntityKind::Requirement,
            EntityKind::Invariant,
            EntityKind::Operation,
        ],
        ignores_empty: false,
    },
    FieldTargets {
        pack: SECURITY,
        field: "privilege",
        kinds: &[EntityKind::Component, EntityKind::Extern],
        ignores_empty: true,
    },
    FieldTargets {
        pack: SECURITY,
        field: "integrity",
        kinds: &[EntityKind::Interface, EntityKind::State],
        ignores_empty: true,
    },
    FieldTargets {
        pack: SECURITY,
        field: "confidentiality",
        kinds: &[EntityKind::Interface, EntityKind::State],
        ignores_empty: true,
    },
    FieldTargets {
        pack: SECURITY,
        field: "sanitizes",
        kinds: &[EntityKind::Operation],
        ignores_empty: true,
    },
];

impl FieldTargets {
    fn rejects(&self, pack: &str, kind: EntityKind, fields: &Map<String, Value>) -> bool {
        self.pack == pack
            && !self.kinds.contains(&kind)
            && fields.get(self.field).is_some_and(|value| {
                !self.ignores_empty
                    || !(value.is_null() || value.as_array().is_some_and(Vec::is_empty))
            })
    }

    /// `an interface or state`.
    fn kinds_text(&self) -> String {
        let names: Vec<&str> = self.kinds.iter().map(|kind| kind.as_str()).collect();
        let list = match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
            _ => names.concat(),
        };
        let article = if list.starts_with(['a', 'e', 'i', 'o', 'u']) {
            "an"
        } else {
            "a"
        };
        format!("{article} {list}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnchorField {
    Code,
    Verifiers,
}

/// Anchor written as a string literal.
#[derive(Debug)]
struct AnchorSite {
    field: AnchorField,
    /// Display form of the anchor, such as `symbol:wal::append`.
    anchor: String,
    line: u64,
}

/// `Bind` written in the `binds` of an entity, or in a top-level variable that it names.
#[derive(Debug)]
struct BindSite {
    pack: Option<String>,
    line: u64,
    anchors: Vec<AnchorSite>,
}

/// The `Bind` sites of one entity declaration, in source order.
#[derive(Debug)]
struct EntitySites {
    /// Location of the declaration. A site is in the same file.
    declared: SourceLoc,
    binds: Vec<BindSite>,
}

/// Every `Bind` in the entity declarations of the authored modules.
#[derive(Debug, Default)]
pub(crate) struct BindIndex {
    entities: BTreeMap<EntityKey, EntitySites>,
}

/// Names that one module gives to the packages and values that a `Bind` can come from.
pub(crate) struct ModuleScope<'a> {
    /// Import alias to pack name.
    packs: BTreeMap<&'a str, &'a str>,
    /// Import aliases for `ael`.
    ael_aliases: Vec<String>,
    /// Top-level variables.
    variables: BTreeMap<String, &'a Expr>,
}

impl<'a> ModuleScope<'a> {
    pub(crate) fn new(parsed: &'a ParsedModule) -> Self {
        let mut packs = BTreeMap::new();
        let ael_aliases = parsed.names_of_import("ael");
        let mut variables = BTreeMap::new();
        for stmt in &parsed.module.body {
            match &stmt.node {
                Stmt::Import(import) => {
                    let path = import.path.node.as_str();
                    let pack = if path == "ael.impl" {
                        Some(IMPL)
                    } else {
                        path.strip_prefix("packs.")
                    };
                    if let Some(pack) = pack {
                        let alias = import.asname.as_ref().map_or(pack, |name| &name.node);
                        packs.insert(alias, pack);
                    }
                }
                Stmt::Assign(assign) => {
                    if let [target] = assign.targets.as_slice() {
                        variables.insert(target.node.get_name().to_owned(), &assign.value.node);
                    }
                }
                _ => {}
            }
        }
        Self {
            packs,
            ael_aliases,
            variables,
        }
    }

    /// Pack of a schema named `<module>.Bind`.
    fn bind_pack(&self, name: &Identifier) -> Option<&'a str> {
        match name.names.as_slice() {
            [module, schema] if schema.node == "Bind" => {
                self.packs.get(module.node.as_str()).copied()
            }
            _ => None,
        }
    }

    /// True when `name` is `<ael_alias>.Bind`.
    fn is_core_bind(&self, name: &Identifier) -> bool {
        module_member(name, &self.ael_aliases) == Some("Bind")
    }
}

impl BindIndex {
    /// Record the `binds` of one entity declaration.
    pub(crate) fn insert(
        &mut self,
        key: EntityKey,
        declared: SourceLoc,
        declaration: &SchemaExpr,
        scope: &ModuleScope<'_>,
    ) {
        let mut walker = BindWalker {
            scope,
            in_binds: false,
            in_bind: false,
            field: None,
            expanding: BTreeSet::new(),
            sites: Vec::new(),
        };
        walker.walk_expr(&declaration.config.node);
        self.entities.entry(key).or_insert(EntitySites {
            declared,
            binds: walker.sites,
        });
    }

    /// Remove `binds` from an evaluated entity. Reports a field that is not valid on this kind of
    /// entity, and drops it so that the rest still decodes.
    pub(crate) fn split(
        &self,
        entity: &mut Value,
        key: &EntityKey,
        fallback: &SourceLoc,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Vec<EvaluatedBind> {
        let Some(Value::Array(items)) = entity
            .as_object_mut()
            .and_then(|fields| fields.remove("binds"))
        else {
            return Vec::new();
        };
        let sites = self.entities.get(key);
        let declared = sites.map_or(fallback, |sites| &sites.declared);
        let count = items.len();
        let mut seen: Vec<String> = Vec::new();
        let mut out = Vec::with_capacity(count);
        for (index, item) in items.into_iter().enumerate() {
            let Value::Object(mut fields) = item else {
                continue;
            };
            let pack = match fields.remove("pack") {
                Some(Value::String(pack)) => pack,
                _ => String::new(),
            };
            let nth = seen.iter().filter(|other| **other == pack).count();
            seen.push(pack.clone());
            let site = sites.and_then(|sites| sites.locate(&pack, nth, index, count));
            let loc = SourceLoc {
                file: declared.file.clone(),
                line: site.map_or(declared.line, |site| site.line),
            };
            let mut report = |message| {
                diagnostics.push(
                    Diagnostic::new(Rule::SpecInvalidBind, message)
                        .with_entity(key.clone())
                        .with_loc(Some(loc.clone())),
                );
            };
            if ![IMPL, SECURITY].contains(&pack.as_str()) {
                report(format!(
                    "`binds` of {key} has an entry that belongs to no pack. Write the `Bind` of a pack, such as `impl.Bind`"
                ));
                continue;
            }
            for rule in &FIELD_TARGETS {
                if rule.rejects(&pack, key.kind, &fields) {
                    report(format!(
                        "`{}` in `{pack}.Bind` is valid only on {}, not on {key}",
                        rule.field,
                        rule.kinds_text(),
                    ));
                    fields.remove(rule.field);
                }
            }
            fields.insert(
                "target".to_owned(),
                json!({ "kind": key.kind.as_str(), "id": key.id.as_str() }),
            );
            let anchors = site.map_or_else(Vec::new, |site| {
                site.anchors
                    .iter()
                    .map(|anchor| {
                        let loc = SourceLoc {
                            file: declared.file.clone(),
                            line: anchor.line,
                        };
                        (anchor.field, anchor.anchor.clone(), loc)
                    })
                    .collect()
            });
            out.push(EvaluatedBind {
                key: key.clone(),
                pack,
                value: Value::Object(fields),
                loc,
                anchors,
            });
        }
        out
    }
}

impl EntitySites {
    /// Site of the evaluated bind at `index` of `count`, which is the `nth` of its pack.
    ///
    /// The position decides when every evaluated bind has one site. A condition or a comprehension
    /// breaks that, and then the order within the pack does.
    fn locate(&self, pack: &str, nth: usize, index: usize, count: usize) -> Option<&BindSite> {
        if self.binds.len() == count {
            return self.binds.get(index);
        }
        let mut of_pack = self
            .binds
            .iter()
            .filter(|site| site.pack.as_deref() == Some(pack));
        of_pack.clone().nth(nth).or_else(|| of_pack.next_back())
    }
}

/// One evaluated `Bind`, split off its entity.
#[derive(Debug)]
pub(crate) struct EvaluatedBind {
    key: EntityKey,
    pack: String,
    /// Fields of the `Bind`, with `target` instead of `pack`.
    value: Value,
    loc: SourceLoc,
    anchors: Vec<(AnchorField, String, SourceLoc)>,
}

/// The binds of a workspace in the form that [`ael_model::Graph`] takes.
#[derive(Default)]
pub(crate) struct DecodedBinds {
    pub(crate) impl_binds: Vec<ImplBinding>,
    pub(crate) security_binds: Vec<SecurityBinding>,
    pub(crate) anchor_locs: BTreeMap<EntityKey, AnchorLocs>,
}

impl EvaluatedBind {
    /// # Errors
    /// Returns an error if a field does not have the shape that the schema promises.
    pub(crate) fn decode_into(self, out: &mut DecodedBinds) -> Result<()> {
        let failed = |err| anyhow!("decoding {}.Bind from KCL output: {err}", self.pack);
        if self.pack == SECURITY {
            let mut bind: SecurityBinding = serde_json::from_value(self.value).map_err(failed)?;
            bind.loc = Some(self.loc);
            out.security_binds.push(bind);
            return Ok(());
        }
        let mut bind: ImplBinding = serde_json::from_value(self.value).map_err(failed)?;
        let line_of = |field, anchor: String| {
            self.anchors
                .iter()
                .find(|(of, written, _)| *of == field && *written == anchor)
                .map(|(_, _, loc)| loc.clone())
        };
        if let Entry::Vacant(slot) = out.anchor_locs.entry(self.key) {
            let locs = slot.insert(AnchorLocs::default());
            for item in &bind.code {
                if let Some(loc) = line_of(AnchorField::Code, item.to_string()) {
                    locs.insert_code(item, loc);
                }
            }
            for item in &bind.verifiers {
                if let Some(loc) = line_of(AnchorField::Verifiers, item.to_string()) {
                    locs.insert_verifier(item, loc);
                }
            }
        }
        bind.loc = Some(self.loc);
        out.impl_binds.push(bind);
        Ok(())
    }
}

/// Report every `Bind` that is a top-level statement of `parsed`, alone, inside an `if`, or in a
/// list (with or without a config block). KCL accepts it, but no entity has it.
///
/// `target_of` resolves a reference argument to the entity it names.
pub(crate) fn detached_binds(
    parsed: &ParsedModule,
    scope: &ModuleScope<'_>,
    target_of: impl Fn(&Expr) -> Option<EntityKey>,
) -> Vec<Diagnostic> {
    fn collect_expr<'a>(expr: &'a Expr, out: &mut Vec<(&'a Identifier, u64, Option<&'a Expr>)>) {
        match expr {
            Expr::Schema(schema) => out.push((
                &schema.name.node,
                schema.name.line,
                schema.args.first().map(|arg| &arg.node),
            )),
            Expr::Call(call) => {
                if let Expr::Identifier(ident) = &call.func.node {
                    out.push((
                        ident,
                        call.func.line,
                        call.args.first().map(|arg| &arg.node),
                    ));
                }
            }
            Expr::Paren(paren) => collect_expr(&paren.expr.node, out),
            Expr::If(if_expr) => {
                collect_expr(&if_expr.body.node, out);
                collect_expr(&if_expr.orelse.node, out);
            }
            Expr::List(list) => {
                for item in &list.elts {
                    collect_expr(&item.node, out);
                }
            }
            Expr::ListIfItem(if_item) => {
                for item in &if_item.exprs {
                    collect_expr(&item.node, out);
                }
                if let Some(orelse) = &if_item.orelse {
                    collect_expr(&orelse.node, out);
                }
            }
            Expr::ListComp(comp) => collect_expr(&comp.elt.node, out),
            _ => {}
        }
    }

    fn collect_stmts<'a>(
        stmts: &'a [NodeRef<Stmt>],
        out: &mut Vec<(&'a Identifier, u64, Option<&'a Expr>)>,
    ) {
        for stmt in stmts {
            match &stmt.node {
                Stmt::Expr(stmt) => {
                    for expr in &stmt.exprs {
                        collect_expr(&expr.node, out);
                    }
                }
                Stmt::If(if_stmt) => {
                    collect_stmts(&if_stmt.body, out);
                    collect_stmts(&if_stmt.orelse, out);
                }
                _ => {}
            }
        }
    }

    let mut sites = Vec::new();
    collect_stmts(&parsed.module.body, &mut sites);
    sites
        .into_iter()
        .filter_map(|(name, line, first_arg)| {
            let entity = || {
                first_arg
                    .and_then(&target_of)
                    .map_or_else(|| "the entity it describes".to_owned(), |k| k.to_string())
            };
            let message = if let Some(pack) = scope.bind_pack(name) {
                let entity = entity();
                format!(
                    "`{pack}.Bind` stands outside an entity, so it binds nothing. Move it into {entity}: `binds = [{pack}.Bind {{...}}]`"
                )
            } else if scope.is_core_bind(name) {
                let entity = entity();
                format!(
                    "`ael.Bind` stands outside an entity and belongs to no pack, so it binds nothing. Move a pack's `Bind`, such as `impl.Bind`, into {entity}: `binds = [impl.Bind {{...}}]`"
                )
            } else {
                return None;
            };
            Some(
                Diagnostic::new(Rule::SpecSchema, message).with_loc(Some(SourceLoc {
                    file: parsed.path.clone(),
                    line,
                })),
            )
        })
        .collect()
}

/// Report imports of a built-in pack that `[ael] packs` does not enable. KCL would only say that
/// the module has no `Bind`.
pub(crate) fn disabled_pack_imports(
    parsed: &ParsedModule,
    packs_path: Option<&Path>,
    enabled: &BTreeSet<PackId>,
) -> Vec<Diagnostic> {
    if packs_path.is_some_and(|path| path != Path::new(".gen/packs")) {
        return Vec::new();
    }
    parsed
        .module
        .body
        .iter()
        .filter_map(|stmt| {
            let Stmt::Import(import) = &stmt.node else {
                return None;
            };
            let name = import.path.node.strip_prefix("packs.")?;
            let pack: PackId = name.parse().ok()?;
            (!enabled.contains(&pack)).then(|| {
                Diagnostic::new(
                    Rule::SpecSchema,
                    format!(
                        "the `{pack}` pack is not enabled. Add it to `packs` under `[ael]` in `.ael/kcl.mod`: `packs = [\"{pack}\"]`"
                    ),
                )
                .with_loc(Some(SourceLoc {
                    file: parsed.path.clone(),
                    line: stmt.line,
                }))
            })
        })
        .collect()
}

/// Report removed lowercase anchor calls (`impl.symbol`, `impl.file`, `impl.glob`, `impl.package`).
///
/// Because `Glob[glob: str]` et al. declare non-underscored schema arguments, KCL resolves
/// `impl.symbol` to a `str` rather than reporting a missing attribute, producing an unhelpful
/// `'str' object is not callable` error unless caught statically here.
pub(crate) fn lowercase_impl_anchors(parsed: &ParsedModule) -> Vec<Diagnostic> {
    let impl_aliases = parsed.names_of_import("ael.impl");
    if impl_aliases.is_empty() {
        return Vec::new();
    }

    struct LowercaseAnchorWalker<'a> {
        file: &'a Path,
        impl_aliases: &'a [String],
        diagnostics: Vec<Diagnostic>,
    }

    impl LowercaseAnchorWalker<'_> {
        fn check_ident(&mut self, ident: &Identifier, line: u64) {
            let Some(member) = module_member(ident, self.impl_aliases) else {
                return;
            };
            let replacement = match member {
                "symbol" => "Symbol",
                "file" => "File",
                "glob" => "Glob",
                "package" => "Package",
                _ => return,
            };
            self.diagnostics.push(
                Diagnostic::new(
                    Rule::SpecSchema,
                    format!("`impl.{member}` was removed; use `impl.{replacement}(...)` instead"),
                )
                .with_loc(Some(SourceLoc {
                    file: self.file.to_path_buf(),
                    line,
                })),
            );
        }
    }

    impl MutSelfWalker for LowercaseAnchorWalker<'_> {
        fn walk_call_expr(&mut self, call: &CallExpr) {
            if let Expr::Identifier(ident) = &call.func.node {
                self.check_ident(ident, call.func.line);
            }
            for arg in &call.args {
                self.walk_expr(&arg.node);
            }
            for kw in &call.keywords {
                self.walk_keyword(&kw.node);
            }
        }

        fn walk_schema_expr(&mut self, schema: &SchemaExpr) {
            self.check_ident(&schema.name.node, schema.name.line);
            for arg in &schema.args {
                self.walk_expr(&arg.node);
            }
            for kw in &schema.kwargs {
                self.walk_keyword(&kw.node);
            }
            self.walk_expr(&schema.config.node);
        }
    }

    let mut walker = LowercaseAnchorWalker {
        file: &parsed.path,
        impl_aliases: &impl_aliases,
        diagnostics: Vec::new(),
    };
    walker.walk_module(&parsed.module);
    walker.diagnostics
}

/// Kind of the anchor that `impl.<schema>` builds. It is also the name of the only parameter.
fn anchor_kind(schema: &str) -> Option<&'static str> {
    match schema {
        "Symbol" => Some("symbol"),
        "File" => Some("file"),
        "Glob" => Some("glob"),
        "Package" => Some("package"),
        _ => None,
    }
}

/// Collects the `Bind` sites in the `binds` of one entity, following top-level variables of the
/// module.
struct BindWalker<'a, 's> {
    scope: &'s ModuleScope<'a>,
    in_binds: bool,
    in_bind: bool,
    field: Option<AnchorField>,
    /// Variables being followed, to stop at a cycle.
    expanding: BTreeSet<String>,
    sites: Vec<BindSite>,
}

impl BindWalker<'_, '_> {
    fn walk_entries(&mut self, items: &[NodeRef<ConfigEntry>]) {
        for item in items {
            let key = item.node.key.as_ref().and_then(|key| match &key.node {
                Expr::Identifier(ident) => Some(ident.get_name()),
                Expr::StringLit(lit) => Some(lit.value.clone()),
                _ => None,
            });
            let (in_binds, field) = (self.in_binds, self.field);
            match key.as_deref() {
                Some("binds") if !self.in_binds => self.in_binds = true,
                Some("code") if self.in_bind => self.field = Some(AnchorField::Code),
                Some("verifiers") if self.in_bind => self.field = Some(AnchorField::Verifiers),
                // Another field of the entity or of the `Bind`.
                Some(_) => continue,
                // A nested `if`, or an unpacked value.
                None => {}
            }
            self.walk_expr(&item.node.value.node);
            (self.in_binds, self.field) = (in_binds, field);
        }
    }

    fn record_anchor(&mut self, kind: &str, target: Option<&Expr>, line: u64) {
        if let Some(field) = self.field
            && let Some(target) = target.and_then(string_literal)
            && let Some(site) = self.sites.last_mut()
        {
            site.anchors.push(AnchorSite {
                field,
                anchor: format!("{kind}:{target}"),
                line,
            });
        }
    }
}

impl MutSelfWalker for BindWalker<'_, '_> {
    fn walk_config_expr(&mut self, config: &ConfigExpr) {
        self.walk_entries(&config.items);
    }

    fn walk_config_if_entry_expr(&mut self, config: &ConfigIfEntryExpr) {
        self.walk_entries(&config.items);
        if let Some(orelse) = &config.orelse {
            self.walk_expr(&orelse.node);
        }
    }

    fn walk_schema_expr(&mut self, schema: &SchemaExpr) {
        let name = schema.name.node.names.last().map(|name| name.node.as_str());
        if self.in_binds && !self.in_bind && name == Some("Bind") {
            self.sites.push(BindSite {
                pack: self.scope.bind_pack(&schema.name.node).map(str::to_owned),
                line: schema.name.line,
                anchors: Vec::new(),
            });
            self.in_bind = true;
            self.walk_expr(&schema.config.node);
            self.in_bind = false;
        } else if let Some(kind) = name.and_then(anchor_kind) {
            let target = schema.args.first().map(|arg| &arg.node).or_else(|| {
                schema.kwargs.iter().find_map(|kwarg| {
                    (kwarg.node.arg.node.get_name() == kind)
                        .then(|| kwarg.node.value.as_ref().map(|value| &value.node))
                        .flatten()
                })
            });
            self.record_anchor(kind, target, schema.name.line);
        }
    }

    fn walk_call_expr(&mut self, call: &CallExpr) {
        // An anchor without a config block parses as a call.
        if let Some(kind) = callee_name(call).as_deref().and_then(anchor_kind) {
            let target = call.args.first().or_else(|| keyword(call, kind));
            self.record_anchor(kind, target.map(|arg| &arg.node), call.func.line);
            return;
        }
        for arg in &call.args {
            self.walk_expr(&arg.node);
        }
    }

    fn walk_identifier(&mut self, ident: &Identifier) {
        let [name] = ident.names.as_slice() else {
            return;
        };
        if let Some(value) = self.scope.variables.get(&name.node).copied()
            && self.expanding.insert(name.node.clone())
        {
            self.walk_expr(value);
            self.expanding.remove(&name.node);
        }
    }
}

#[derive(Debug, Clone)]
enum BindKind {
    Pack(String),
    Core,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum VarKey {
    /// File-private `_`-prefixed variable in `group[file_idx]`.
    Private(usize, String),
    /// Package-visible variable shared across files in one directory.
    Public(String),
}

impl VarKey {
    fn for_name(file_idx: usize, name: &str) -> Self {
        if name.starts_with('_') {
            Self::Private(file_idx, name.to_owned())
        } else {
            Self::Public(name.to_owned())
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Private(_, name) | Self::Public(name) => name,
        }
    }
}

#[derive(Default)]
struct VarNode {
    /// True when this variable instantiates an entity, calls an imported local helper, or is an
    /// exported public symbol of `.ael/ext/`.
    is_root: bool,
    /// Top-level variables referenced in this variable's RHS.
    refs: BTreeSet<VarKey>,
    /// Calls to local top-level variables `(callee, argument refs)` made in this variable's RHS.
    local_calls: Vec<(VarKey, BTreeSet<VarKey>)>,
    /// First standalone `Bind` directly defined by this variable outside any entity `SchemaExpr`.
    bind_site: Option<(BindKind, SourceLoc)>,
}

/// Report top-level variables that define a `Bind` (`impl.Bind`, `security.Bind`, or `ael.Bind`)
/// without reaching any entity declaration in the same file (for `_`-prefixed variables) or
/// directory (for public variables).
///
/// Runs after Pass 2 on files whose directory compiled cleanly, so schema errors such as a
/// removed positional argument on `impl.Bind(...)` keep their `spec/schema` diagnostic.
pub(crate) fn unused_bind_variables(
    modules: &[ParsedModule],
    ael_dir: &Path,
    ext_files: &[PathBuf],
    failed_files: &BTreeSet<PathBuf>,
    failed_live_dirs: &BTreeSet<PathBuf>,
    hierarchy: &SchemaHierarchy,
) -> Vec<Diagnostic> {
    let ext_set: BTreeSet<&Path> = ext_files.iter().map(PathBuf::as_path).collect();
    let mut groups: BTreeMap<(bool, PathBuf), Vec<&ParsedModule>> = BTreeMap::new();
    for parsed in modules {
        if failed_files.contains(&parsed.path) {
            continue;
        }
        let is_ext = ext_set.contains(parsed.path.as_path());
        let dir = parsed.path.parent().unwrap_or(ael_dir).to_path_buf();
        if !is_ext && failed_live_dirs.contains(&dir) {
            continue;
        }
        groups.entry((is_ext, dir)).or_default().push(parsed);
    }

    let mut diagnostics = Vec::new();
    for ((is_ext, _), group) in groups {
        diagnostics.extend(check_group_unused_binds(&group, is_ext, hierarchy));
    }
    diagnostics.sort_by(|a, b| {
        let a_loc = a.loc.as_ref();
        let b_loc = b.loc.as_ref();
        (
            a_loc.map(|l| l.file.as_path()),
            a_loc.map(|l| l.line),
            a.message.as_str(),
        )
            .cmp(&(
                b_loc.map(|l| l.file.as_path()),
                b_loc.map(|l| l.line),
                b.message.as_str(),
            ))
    });
    diagnostics
}

fn check_group_unused_binds(
    group: &[&ParsedModule],
    is_ext: bool,
    hierarchy: &SchemaHierarchy,
) -> Vec<Diagnostic> {
    let mut nodes: BTreeMap<VarKey, VarNode> = BTreeMap::new();
    let mut root_refs: BTreeSet<VarKey> = BTreeSet::new();
    let mut top_local_calls: Vec<(VarKey, BTreeSet<VarKey>)> = Vec::new();

    for (file_idx, parsed) in group.iter().enumerate() {
        let scope = ModuleScope::new(parsed);
        collect_group_stmts(
            &parsed.module.body,
            file_idx,
            parsed,
            &scope,
            is_ext,
            hierarchy,
            &mut nodes,
            &mut root_refs,
            &mut top_local_calls,
        );
    }

    // BFS from every root node and top-level root statement.
    let mut reachable: BTreeSet<VarKey> = BTreeSet::new();
    let mut queue: VecDeque<VarKey> = VecDeque::new();
    let mark = |key: VarKey, reachable: &mut BTreeSet<VarKey>, queue: &mut VecDeque<VarKey>| {
        if reachable.insert(key.clone()) {
            queue.push_back(key);
        }
    };

    for (key, node) in &nodes {
        if node.is_root {
            mark(key.clone(), &mut reachable, &mut queue);
        }
    }
    for key in root_refs {
        mark(key, &mut reachable, &mut queue);
    }

    // Expand `refs` and local calls into entity-building lambdas to a fixed point.
    loop {
        let before = reachable.len();
        while let Some(key) = queue.pop_front() {
            if let Some(node) = nodes.get(&key) {
                for next in &node.refs {
                    mark(next.clone(), &mut reachable, &mut queue);
                }
            }
        }
        // Any call whose callee is already reachable as an entity-building root (or reaches one)
        // passes its arguments into that root.
        for (callee, arg_refs) in &top_local_calls {
            if reachable.contains(callee) {
                for arg in arg_refs {
                    mark(arg.clone(), &mut reachable, &mut queue);
                }
            }
        }
        let nested_calls: Vec<(VarKey, Vec<VarKey>)> = nodes
            .values()
            .flat_map(|node| node.local_calls.iter())
            .filter(|(callee, _)| reachable.contains(callee))
            .map(|(callee, args)| (callee.clone(), args.iter().cloned().collect()))
            .collect();
        for (_, args) in nested_calls {
            for arg in args {
                mark(arg, &mut reachable, &mut queue);
            }
        }
        if reachable.len() == before {
            break;
        }
    }

    nodes
        .into_iter()
        .filter_map(|(key, node)| {
            if reachable.contains(&key) {
                return None;
            }
            let (kind, loc) = node.bind_site?;
            let var = key.name();
            let message = match kind {
                BindKind::Pack(pack) => format!(
                    "top-level variable `{var}` defines `{pack}.Bind`, which no entity lists in `binds`; attach it in an entity's `binds = [...]` or remove it"
                ),
                BindKind::Core => format!(
                    "top-level variable `{var}` defines `ael.Bind`, which no entity lists in `binds`; move a pack's `Bind`, such as `impl.Bind`, into an entity's `binds = [...]` or remove it"
                ),
            };
            Some(Diagnostic::new(Rule::SpecInvalidBind, message).with_loc(Some(loc)))
        })
        .collect()
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal AST collector threading per-group graph builders"
)]
fn collect_group_stmts(
    stmts: &[NodeRef<Stmt>],
    file_idx: usize,
    parsed: &ParsedModule,
    scope: &ModuleScope<'_>,
    is_ext: bool,
    hierarchy: &SchemaHierarchy,
    nodes: &mut BTreeMap<VarKey, VarNode>,
    root_refs: &mut BTreeSet<VarKey>,
    top_local_calls: &mut Vec<(VarKey, BTreeSet<VarKey>)>,
) {
    for stmt in stmts {
        match &stmt.node {
            Stmt::Assign(assign) => {
                let analysis = analyze_expr(&assign.value.node, file_idx, parsed, scope, hierarchy);
                for target in &assign.targets {
                    let name = target.node.get_name();
                    let key = VarKey::for_name(file_idx, name);
                    let node = nodes.entry(key).or_default();
                    node.is_root |= analysis.is_root || (is_ext && !name.starts_with('_'));
                    node.refs.extend(analysis.refs.iter().cloned());
                    node.local_calls
                        .extend(analysis.local_calls.iter().cloned());
                    if node.bind_site.is_none()
                        && let Some((kind, line)) = &analysis.standalone_bind
                    {
                        node.bind_site = Some((
                            kind.clone(),
                            SourceLoc {
                                file: parsed.path.clone(),
                                line: *line,
                            },
                        ));
                    }
                }
            }
            Stmt::Unification(unif) => {
                let Some(name) = unif.target.node.names.first().map(|n| n.node.as_str()) else {
                    continue;
                };
                let analysis =
                    analyze_schema_expr(&unif.value.node, file_idx, parsed, scope, hierarchy);
                let key = VarKey::for_name(file_idx, name);
                let node = nodes.entry(key).or_default();
                node.is_root |= analysis.is_root || (is_ext && !name.starts_with('_'));
                node.refs.extend(analysis.refs);
                node.local_calls.extend(analysis.local_calls);
                if node.bind_site.is_none()
                    && let Some((kind, line)) = analysis.standalone_bind
                {
                    node.bind_site = Some((
                        kind,
                        SourceLoc {
                            file: parsed.path.clone(),
                            line,
                        },
                    ));
                }
            }
            Stmt::AugAssign(aug) => {
                let name = aug.target.node.get_name();
                let analysis = analyze_expr(&aug.value.node, file_idx, parsed, scope, hierarchy);
                let key = VarKey::for_name(file_idx, name);
                let node = nodes.entry(key).or_default();
                node.is_root |= analysis.is_root || (is_ext && !name.starts_with('_'));
                node.refs.extend(analysis.refs);
                node.local_calls.extend(analysis.local_calls);
                if node.bind_site.is_none()
                    && let Some((kind, line)) = analysis.standalone_bind
                {
                    node.bind_site = Some((
                        kind,
                        SourceLoc {
                            file: parsed.path.clone(),
                            line,
                        },
                    ));
                }
            }
            Stmt::Schema(schema_stmt) => {
                let mut analyzer = ExprAnalyzer::new(file_idx, parsed, scope, hierarchy);
                analyzer.walk_schema_stmt(schema_stmt);
                root_refs.extend(analyzer.refs);
                top_local_calls.extend(analyzer.local_calls);
            }
            Stmt::Expr(expr_stmt) => {
                for expr in &expr_stmt.exprs {
                    let analysis = analyze_expr(&expr.node, file_idx, parsed, scope, hierarchy);
                    if analysis.is_root {
                        root_refs.extend(analysis.refs);
                    }
                    top_local_calls.extend(analysis.local_calls);
                }
            }
            Stmt::If(if_stmt) => {
                collect_group_stmts(
                    &if_stmt.body,
                    file_idx,
                    parsed,
                    scope,
                    is_ext,
                    hierarchy,
                    nodes,
                    root_refs,
                    top_local_calls,
                );
                collect_group_stmts(
                    &if_stmt.orelse,
                    file_idx,
                    parsed,
                    scope,
                    is_ext,
                    hierarchy,
                    nodes,
                    root_refs,
                    top_local_calls,
                );
            }
            _ => {}
        }
    }
}

struct ExprAnalysis {
    is_root: bool,
    refs: BTreeSet<VarKey>,
    local_calls: Vec<(VarKey, BTreeSet<VarKey>)>,
    standalone_bind: Option<(BindKind, u64)>,
}

fn analyze_expr(
    expr: &Expr,
    file_idx: usize,
    parsed: &ParsedModule,
    scope: &ModuleScope<'_>,
    hierarchy: &SchemaHierarchy,
) -> ExprAnalysis {
    let mut analyzer = ExprAnalyzer::new(file_idx, parsed, scope, hierarchy);
    analyzer.walk_expr(expr);
    analyzer.finish()
}

fn analyze_schema_expr(
    schema: &SchemaExpr,
    file_idx: usize,
    parsed: &ParsedModule,
    scope: &ModuleScope<'_>,
    hierarchy: &SchemaHierarchy,
) -> ExprAnalysis {
    let mut analyzer = ExprAnalyzer::new(file_idx, parsed, scope, hierarchy);
    analyzer.walk_schema_expr(schema);
    analyzer.finish()
}

struct ExprAnalyzer<'a> {
    file_idx: usize,
    parsed: &'a ParsedModule,
    scope: &'a ModuleScope<'a>,
    hierarchy: &'a SchemaHierarchy,
    /// Depth inside an entity `SchemaExpr` or `LambdaExpr`, where a `Bind` is not a standalone
    /// top-level bind value.
    suppress_bind_depth: usize,
    /// Depth inside a `LambdaExpr` or `SchemaStmt` body, where calls do not run eagerly.
    deferred_depth: usize,
    /// Stack of locally shadowed names (lambda parameters and comprehension loop variables).
    shadowed: Vec<BTreeSet<String>>,
    is_root: bool,
    refs: BTreeSet<VarKey>,
    local_calls: Vec<(VarKey, BTreeSet<VarKey>)>,
    standalone_bind: Option<(BindKind, u64)>,
}

impl<'a> ExprAnalyzer<'a> {
    fn new(
        file_idx: usize,
        parsed: &'a ParsedModule,
        scope: &'a ModuleScope<'a>,
        hierarchy: &'a SchemaHierarchy,
    ) -> Self {
        Self {
            file_idx,
            parsed,
            scope,
            hierarchy,
            suppress_bind_depth: 0,
            deferred_depth: 0,
            shadowed: Vec::new(),
            is_root: false,
            refs: BTreeSet::new(),
            local_calls: Vec::new(),
            standalone_bind: None,
        }
    }

    fn finish(self) -> ExprAnalysis {
        ExprAnalysis {
            is_root: self.is_root,
            refs: self.refs,
            local_calls: self.local_calls,
            standalone_bind: self.standalone_bind,
        }
    }

    fn is_shadowed(&self, name: &str) -> bool {
        self.shadowed.iter().any(|frame| frame.contains(name))
    }

    fn record_bind(&mut self, ident: &Identifier, line: u64) -> bool {
        if let Some(pack) = self.scope.bind_pack(ident) {
            if self.suppress_bind_depth == 0 && self.standalone_bind.is_none() {
                self.standalone_bind = Some((BindKind::Pack(pack.to_owned()), line));
            }
            return true;
        }
        if self.scope.is_core_bind(ident) {
            if self.suppress_bind_depth == 0 && self.standalone_bind.is_none() {
                self.standalone_bind = Some((BindKind::Core, line));
            }
            return true;
        }
        false
    }

    fn record_var_ref(&mut self, name: &str) {
        if !self.is_shadowed(name) {
            self.refs.insert(VarKey::for_name(self.file_idx, name));
        }
    }

    fn walk_comp_clauses_and<F: FnOnce(&mut Self)>(
        &mut self,
        generators: &[NodeRef<CompClause>],
        body: F,
    ) {
        let mut frame = BTreeSet::new();
        for clause in generators {
            self.walk_expr(&clause.node.iter.node);
            for target in &clause.node.targets {
                if let Some(first) = target.node.names.first() {
                    frame.insert(first.node.clone());
                }
            }
            self.shadowed.push(frame.clone());
            for cond in &clause.node.ifs {
                self.walk_expr(&cond.node);
            }
            self.shadowed.pop();
        }
        self.shadowed.push(frame);
        body(self);
        self.shadowed.pop();
    }

    fn visit_config_entry(&mut self, entry: &ConfigEntry) {
        // Plain identifier keys (`{ code = ... }`) name schema attributes, not variables.
        if let Some(key) = &entry.key
            && !matches!(key.node, Expr::Identifier(_) | Expr::StringLit(_))
        {
            self.walk_expr(&key.node);
        }
        self.walk_expr(&entry.value.node);
    }
}

impl MutSelfWalker for ExprAnalyzer<'_> {
    fn walk_schema_stmt(&mut self, schema_stmt: &SchemaStmt) {
        let mut frame = BTreeSet::new();
        if let Some(args) = &schema_stmt.args {
            for arg in &args.node.args {
                if let Some(first) = arg.node.names.first() {
                    frame.insert(first.node.clone());
                }
            }
        }
        self.shadowed.push(frame);
        self.suppress_bind_depth += 1;
        self.deferred_depth += 1;
        for stmt in &schema_stmt.body {
            self.walk_stmt(&stmt.node);
        }
        for check in &schema_stmt.checks {
            self.walk_check_expr(&check.node);
        }
        self.deferred_depth -= 1;
        self.suppress_bind_depth -= 1;
        self.shadowed.pop();
    }

    fn walk_unification_stmt(&mut self, unif: &UnificationStmt) {
        self.walk_schema_expr(&unif.value.node);
    }

    fn walk_schema_attr(&mut self, attr: &SchemaAttr) {
        if let Some(value) = &attr.value {
            self.walk_expr(&value.node);
        }
    }

    fn walk_schema_expr(&mut self, schema: &SchemaExpr) {
        let is_bind = self.record_bind(&schema.name.node, schema.name.line);
        let is_entity = !is_bind
            && self
                .hierarchy
                .resolve_in(&self.parsed.path, &schema.name.node.get_name())
                .is_some();
        if is_entity {
            self.is_root = true;
            self.suppress_bind_depth += 1;
        }
        for arg in &schema.args {
            self.walk_expr(&arg.node);
        }
        for kw in &schema.kwargs {
            self.walk_keyword(&kw.node);
        }
        self.walk_expr(&schema.config.node);
        if is_entity {
            self.suppress_bind_depth -= 1;
        }
    }

    fn walk_call_expr(&mut self, call: &CallExpr) {
        let mut local_callee: Option<VarKey> = None;
        if let Expr::Identifier(ident) = &call.func.node {
            let is_bind = self.record_bind(ident, call.func.line);
            if !is_bind {
                match ident.names.as_slice() {
                    [module, ..]
                        if ident.names.len() >= 2
                            && self
                                .hierarchy
                                .is_local_import(&self.parsed.path, &module.node) =>
                    {
                        self.is_root = true;
                    }
                    [single] if !self.is_shadowed(&single.node) => {
                        let callee = VarKey::for_name(self.file_idx, &single.node);
                        self.refs.insert(callee.clone());
                        local_callee = Some(callee);
                    }
                    _ => {}
                }
            }
        } else {
            self.walk_expr(&call.func.node);
        }

        if let Some(callee) = local_callee
            && self.deferred_depth == 0
        {
            let saved = std::mem::take(&mut self.refs);
            for arg in &call.args {
                self.walk_expr(&arg.node);
            }
            for kw in &call.keywords {
                self.walk_keyword(&kw.node);
            }
            let arg_refs = std::mem::replace(&mut self.refs, saved);
            self.refs.extend(arg_refs.iter().cloned());
            if !arg_refs.is_empty() {
                self.local_calls.push((callee, arg_refs));
            }
        } else {
            for arg in &call.args {
                self.walk_expr(&arg.node);
            }
            for kw in &call.keywords {
                self.walk_keyword(&kw.node);
            }
        }
    }

    fn walk_config_expr(&mut self, config: &ConfigExpr) {
        for item in &config.items {
            self.visit_config_entry(&item.node);
        }
    }

    fn walk_config_if_entry_expr(&mut self, config: &ConfigIfEntryExpr) {
        self.walk_expr(&config.if_cond.node);
        for item in &config.items {
            self.visit_config_entry(&item.node);
        }
        if let Some(orelse) = &config.orelse {
            self.walk_expr(&orelse.node);
        }
    }

    fn walk_keyword(&mut self, kw: &Keyword) {
        if let Some(value) = &kw.value {
            self.walk_expr(&value.node);
        }
    }

    fn walk_lambda_expr(&mut self, lambda: &LambdaExpr) {
        let mut frame = BTreeSet::new();
        if let Some(args) = &lambda.args {
            for default in args.node.defaults.iter().flatten() {
                self.walk_expr(&default.node);
            }
            for arg in &args.node.args {
                if let Some(first) = arg.node.names.first() {
                    frame.insert(first.node.clone());
                }
            }
        }
        self.shadowed.push(frame);
        self.suppress_bind_depth += 1;
        self.deferred_depth += 1;
        for stmt in &lambda.body {
            self.walk_stmt(&stmt.node);
        }
        self.deferred_depth -= 1;
        self.suppress_bind_depth -= 1;
        self.shadowed.pop();
    }

    fn walk_list_comp(&mut self, comp: &ListComp) {
        self.walk_comp_clauses_and(&comp.generators, |this| {
            this.walk_expr(&comp.elt.node);
        });
    }

    fn walk_dict_comp(&mut self, comp: &DictComp) {
        self.walk_comp_clauses_and(&comp.generators, |this| {
            this.visit_config_entry(&comp.entry);
        });
    }

    fn walk_quant_expr(&mut self, quant: &QuantExpr) {
        self.walk_expr(&quant.target.node);
        let mut frame = BTreeSet::new();
        for var in &quant.variables {
            if let Some(first) = var.node.names.first() {
                frame.insert(first.node.clone());
            }
        }
        self.shadowed.push(frame);
        if let Some(if_cond) = &quant.if_cond {
            self.walk_expr(&if_cond.node);
        }
        self.walk_expr(&quant.test.node);
        self.shadowed.pop();
    }

    fn walk_identifier(&mut self, ident: &Identifier) {
        if let Some(first) = ident.names.first() {
            self.record_var_ref(&first.node);
        }
    }
}
