//! `Entity.binds`: the authored line of each `Bind` and anchor, and the checks that need the kind
//! of the entity.
//!
//! A `Bind` does not know its entity, so its KCL `check` cannot restrict a field to some kinds, and
//! KCL locates a `check` on `Entity` at the first line of the declaration. So the compiler splits
//! `binds` off the evaluated entity, checks it here, and takes the lines from the parsed source.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::path::Path;

use ael_model::{
    AnchorLocs, Diagnostic, EntityKey, EntityKind, ImplBinding, PackId, Rule, SecurityBinding,
    SourceLoc,
};
use anyhow::{Result, anyhow};
use kcl_ast::ast::{
    CallExpr, ConfigEntry, ConfigExpr, ConfigIfEntryExpr, Expr, Identifier, NodeRef, SchemaExpr,
    Stmt,
};
use kcl_ast::walker::MutSelfWalker;
use serde_json::{Map, Value, json};

use crate::edge_args::{callee_name, keyword, string_literal};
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
        kinds: &[EntityKind::Component],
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
        match name.names.as_slice() {
            [module, schema] if schema.node == "Bind" => {
                self.ael_aliases.iter().any(|alias| alias == &module.node)
            }
            _ => false,
        }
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
            let target = first_arg.and_then(&target_of);
            let entity = target.map_or_else(
                || "the entity it describes".to_owned(),
                |key| format!("{key}"),
            );
            let message = if let Some(pack) = scope.bind_pack(name) {
                format!(
                    "`{pack}.Bind` stands outside an entity, so it binds nothing. Move it into {entity}: `binds = [{pack}.Bind {{...}}]`"
                )
            } else if scope.is_core_bind(name) {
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
