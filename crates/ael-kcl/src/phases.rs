//! Phase names of a `State`: unique, non-empty, and declared for every transition endpoint.
//!
//! KCL reports a `check` on `State` at the declaration of the state, or at line 1 for a constructor
//! without a config block. So the compiler checks the evaluated values, which see through helpers
//! and variables, and takes the line of the phase from the parsed source.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_model::{Diagnostic, EntityKey, EntityKind, Rule, SourceLoc};
use kcl_ast::ast::{CallExpr, Expr, LambdaExpr, SchemaExpr};
use kcl_ast::walker::MutSelfWalker;
use serde_json::Value;

use crate::edge_args::{keyword, ref_constructor, string_literal};
use crate::layout::ParsedModule;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SiteKind {
    /// `ael.Phase("<name>")`
    Declaration,
    /// `ref.Phase("<name>")`
    Reference,
}

/// A phase declared or referenced by a string literal in authored source.
#[derive(Debug)]
struct PhaseSite {
    kind: SiteKind,
    name: String,
    /// First line of the outermost schema expression around the site. `None` outside any
    /// declaration (such as a shared variable or lambda).
    enclosing: Option<u64>,
    loc: SourceLoc,
}

/// Phases declared and referenced across the authored modules, in source order within a module.
#[derive(Debug, Default)]
pub(crate) struct PhaseIndex {
    sites: Vec<PhaseSite>,
}

impl PhaseIndex {
    pub(crate) fn from_modules<'a>(modules: impl IntoIterator<Item = &'a ParsedModule>) -> Self {
        let mut sites = Vec::new();
        for parsed in modules {
            let mut walker = SiteWalker {
                file: &parsed.path,
                ael_modules: parsed.names_of_import("ael"),
                ref_modules: parsed.names_of_import("ael.ref"),
                enclosing: None,
                in_lambda: false,
                sites: &mut sites,
            };
            walker.walk_module(&parsed.module);
        }
        Self { sites }
    }

    /// Reports blank and duplicate phases of one evaluated entity, and transitions from or to an
    /// undeclared phase. Removes them, so a decoded state has unique phases and no dangling
    /// [`ael_model::PhaseRef`]. Does nothing for an entity that is not a `State`.
    ///
    /// `declared` is the location of the entity, or `None` when discovery did not find it.
    /// `fallback` is used when no authored line matches.
    pub(crate) fn check(
        &self,
        entity: &mut Value,
        key: &EntityKey,
        declared: Option<&SourceLoc>,
        known_states: &BTreeSet<(&Path, u64)>,
        fallback: &SourceLoc,
        diagnostics: &mut Vec<Diagnostic>,
    ) {
        if key.kind != EntityKind::State {
            return;
        }
        let mut report = |kind, name: &str, nth, message| {
            let loc = self
                .locate(kind, name, nth, declared, known_states)
                .or(declared)
                .unwrap_or(fallback);
            diagnostics.push(
                Diagnostic::new(Rule::SpecSchema, message)
                    .with_entity(key.clone())
                    .with_loc(Some(loc.clone())),
            );
        };

        let mut names: Vec<String> = Vec::new();
        if let Some(phases) = entity.get_mut("phases").and_then(Value::as_array_mut) {
            let mut seen: Vec<String> = Vec::new();
            phases.retain(|phase| {
                let Some(name) = phase_name(phase) else {
                    return true;
                };
                let earlier = seen.iter().filter(|other| *other == name).count();
                seen.push(name.to_owned());
                if name.trim().is_empty() {
                    let message = format!("`{key}` declares a phase without a name");
                    report(SiteKind::Declaration, name, earlier, message);
                    return false;
                }
                if earlier > 0 {
                    let message = format!("`{key}` declares the phase `{name}` more than once");
                    report(SiteKind::Declaration, name, earlier, message);
                    return false;
                }
                names.push(name.to_owned());
                true
            });
        }

        let known: BTreeSet<&str> = names.iter().map(String::as_str).collect();
        let listed = names
            .iter()
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>()
            .join(", ");
        if let Some(transitions) = entity.get_mut("transitions").and_then(Value::as_array_mut) {
            if names.is_empty() {
                // KCL requires phases here, so each one was reported as blank.
                transitions.clear();
            }
            let mut ref_counts: BTreeMap<String, usize> = BTreeMap::new();
            transitions.retain(|transition| {
                let mut declared_ends = true;
                for end in ["from", "to"] {
                    let Some(name) = transition.get(end).and_then(phase_name) else {
                        continue;
                    };
                    if !known.contains(name) {
                        declared_ends = false;
                        let count = ref_counts.entry(name.to_owned()).or_insert(0);
                        let nth = *count;
                        *count += 1;
                        let message = format!(
                            "`{key}` has a transition {end} the phase `{name}`, which it does not declare. Its phases are {listed}"
                        );
                        report(SiteKind::Reference, name, nth, message);
                    }
                }
                declared_ends
            });
        }
    }

    /// The `nth` site of `name` inside the declaration at `declared`, or else outside every
    /// declaration, such as in a shared variable. For a state without a known declaration, such as
    /// one built in a comprehension, any site outside known discovered states qualifies.
    fn locate(
        &self,
        kind: SiteKind,
        name: &str,
        nth: usize,
        declared: Option<&SourceLoc>,
        known_states: &BTreeSet<(&Path, u64)>,
    ) -> Option<&SourceLoc> {
        let (inside, outside): (Vec<_>, Vec<_>) = self
            .sites
            .iter()
            .filter(|site| site.kind == kind && site.name == name)
            .filter(|site| match declared {
                Some(loc) => {
                    site.enclosing.is_none()
                        || (site.enclosing == Some(loc.line) && site.loc.file == loc.file)
                }
                None => site
                    .enclosing
                    .is_none_or(|line| !known_states.contains(&(site.loc.file.as_path(), line))),
            })
            .partition(|site| site.enclosing.is_some());
        [inside, outside]
            .iter()
            .find(|sites| !sites.is_empty())
            .and_then(|sites| sites.get(nth).or_else(|| sites.last()))
            .map(|site| &site.loc)
    }
}

fn phase_name(value: &Value) -> Option<&str> {
    value.get("name").and_then(Value::as_str)
}

struct SiteWalker<'a> {
    file: &'a Path,
    /// Names under which the module imports `ael`.
    ael_modules: Vec<String>,
    /// Names under which the module imports `ael.ref`.
    ref_modules: Vec<String>,
    enclosing: Option<u64>,
    in_lambda: bool,
    sites: &'a mut Vec<PhaseSite>,
}

impl SiteWalker<'_> {
    fn is_ael_phase(&self, names: &[kcl_ast::ast::Node<String>]) -> bool {
        matches!(
            names,
            [module, name]
                if self.ael_modules.iter().any(|alias| alias == &module.node)
                    && name.node == "Phase"
        )
    }

    fn record(&mut self, kind: SiteKind, name: Option<String>, line: u64) {
        if let Some(name) = name {
            self.sites.push(PhaseSite {
                kind,
                name,
                enclosing: self.enclosing,
                loc: SourceLoc {
                    file: self.file.to_path_buf(),
                    line,
                },
            });
        }
    }
}

impl MutSelfWalker for SiteWalker<'_> {
    fn walk_schema_expr(&mut self, schema: &SchemaExpr) {
        let line = schema.name.line;
        let is_phase = self.is_ael_phase(&schema.name.node.names);
        if is_phase {
            let name = schema.args.first().or_else(|| {
                schema
                    .kwargs
                    .iter()
                    .find(|kwarg| kwarg.node.arg.node.get_name() == "_name")
                    .and_then(|kwarg| kwarg.node.value.as_ref())
            });
            let name = name.and_then(|expr| string_literal(&expr.node));
            self.record(SiteKind::Declaration, name, line);
        }
        let outer = self.enclosing;
        // A phase in a shared variable or lambda stands outside every declaration.
        if !is_phase && !self.in_lambda {
            self.enclosing.get_or_insert(line);
        }
        for arg in &schema.args {
            self.walk_expr(&arg.node);
        }
        for kwarg in &schema.kwargs {
            self.walk_keyword(&kwarg.node);
        }
        self.walk_expr(&schema.config.node);
        self.enclosing = outer;
    }

    fn walk_lambda_expr(&mut self, lambda: &LambdaExpr) {
        let outer = std::mem::replace(&mut self.in_lambda, true);
        if let Some(arguments) = &lambda.args {
            self.walk_arguments(&arguments.node);
        }
        for stmt in &lambda.body {
            self.walk_stmt(&stmt.node);
        }
        self.in_lambda = outer;
    }

    fn walk_call_expr(&mut self, call: &CallExpr) {
        // The parser also yields a call for `ael.Phase("<name>")` without a config block, so only the
        // module alias tells a reference from a declaration.
        let kind = if ref_constructor(call, &self.ref_modules) == Some("Phase") {
            Some(SiteKind::Reference)
        } else if let Expr::Identifier(ident) = &call.func.node
            && self.is_ael_phase(&ident.names)
        {
            Some(SiteKind::Declaration)
        } else {
            None
        };
        if let Some(kind) = kind {
            let param = match kind {
                SiteKind::Declaration => "_name",
                SiteKind::Reference => "name",
            };
            if let Some(arg) = call.args.first().or_else(|| keyword(call, param)) {
                self.record(kind, string_literal(&arg.node), arg.line);
            }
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
