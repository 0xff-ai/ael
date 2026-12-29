//! Entries of `Flow.steps` that are not an `ael.Step`.
//!
//! KCL reports a wrong list element at the line of the field. The compiler finds the ones written
//! in the list, which include the text and the bare references of earlier versions, and reports
//! each at its own line.

use std::path::Path;

use ael_model::{Diagnostic, EntityKind, Rule, SourceLoc};
use kcl_ast::ast::{ConfigEntry, ConfigExpr, ConfigIfEntryExpr, Expr, NodeRef, SchemaExpr};
use kcl_ast::walker::MutSelfWalker;

use crate::discovery::SchemaHierarchy;
use crate::edge_args::{config_key, keyword, ref_constructor, string_literal};
use crate::layout::ParsedModule;

/// Report every entry of a literal `steps` list in `parsed` that is a text or a reference, and
/// every `ael.Step` that takes any positional or keyword argument.
pub(crate) fn invalid_steps(parsed: &ParsedModule, hierarchy: &SchemaHierarchy) -> Vec<Diagnostic> {
    let mut walker = FlowWalker {
        file: &parsed.path,
        ael_modules: parsed.names_of_import("ael"),
        ref_modules: parsed.names_of_import("ael.ref"),
        hierarchy,
        diagnostics: Vec::new(),
    };
    walker.walk_module(&parsed.module);
    walker.diagnostics
}

struct FlowWalker<'a> {
    file: &'a Path,
    /// Names under which the module imports `ael`.
    ael_modules: Vec<String>,
    /// Names under which the module imports `ael.ref`.
    ref_modules: Vec<String>,
    hierarchy: &'a SchemaHierarchy,
    diagnostics: Vec<Diagnostic>,
}

impl FlowWalker<'_> {
    fn is_ael_step(&self, names: &[kcl_ast::ast::Node<String>]) -> bool {
        matches!(
            names,
            [module, name]
                if self.ael_modules.iter().any(|alias| alias == &module.node)
                    && name.node == "Step"
        )
    }

    /// `ref` call that `expr` is, as an author would write it.
    fn reference(&self, expr: &Expr) -> Option<String> {
        let Expr::Call(call) = expr else {
            return None;
        };
        let constructor = ref_constructor(call, &self.ref_modules)?;
        let target = call.args.first().or_else(|| keyword(call, "id"));
        let id = target.and_then(|target| string_literal(&target.node));
        Some(id.map_or_else(
            || format!("ref.{constructor}(...)"),
            |id| format!("ref.{constructor}(\"{id}\")"),
        ))
    }

    fn step_arg_hint(&self, argument: Option<&Expr>) -> String {
        let run = argument.and_then(|arg| self.reference(arg));
        let run = run.as_deref().unwrap_or("...");
        format!("`ael.Step` has no argument: write `ael.Step {{run = {run}}}`")
    }

    fn check_step_expr(&mut self, expr: &Expr, line: u64) {
        let message = match expr {
            Expr::StringLit(_) | Expr::JoinedString(_) => {
                "a step is an `ael.Step`: write `ael.Step {action = \"...\"}` around the text"
                    .to_owned()
            }
            Expr::ListComp(comp) => {
                self.check_step_expr(&comp.elt.node, comp.elt.line);
                return;
            }
            Expr::ListIfItem(if_item) => {
                for nested in &if_item.exprs {
                    self.check_step_expr(&nested.node, nested.line);
                }
                if let Some(orelse) = &if_item.orelse {
                    self.check_step_expr(&orelse.node, orelse.line);
                }
                return;
            }
            Expr::Schema(schema) => {
                if !self.is_ael_step(&schema.name.node.names) {
                    return;
                }
                let argument = schema
                    .args
                    .first()
                    .map(|arg| &arg.node)
                    .or_else(|| {
                        schema
                            .kwargs
                            .first()
                            .and_then(|kw| kw.node.value.as_ref().map(|v| &v.node))
                    });
                if schema.args.is_empty() && schema.kwargs.is_empty() {
                    return;
                }
                self.step_arg_hint(argument)
            }
            Expr::Call(call) => {
                if let Expr::Identifier(ident) = &call.func.node
                    && self.is_ael_step(&ident.names)
                {
                    if call.args.is_empty() && call.keywords.is_empty() {
                        return;
                    }
                    let argument = call
                        .args
                        .first()
                        .map(|arg| &arg.node)
                        .or_else(|| {
                            call.keywords
                                .first()
                                .and_then(|kw| kw.node.value.as_ref().map(|v| &v.node))
                        });
                    self.step_arg_hint(argument)
                } else {
                    let Some(run) = self.reference(expr) else {
                        return;
                    };
                    format!("a step is an `ael.Step`: write `ael.Step {{run = {run}}}`")
                }
            }
            _ => return,
        };
        let loc = SourceLoc {
            file: self.file.to_path_buf(),
            line,
        };
        self.diagnostics
            .push(Diagnostic::new(Rule::SpecSchema, message).with_loc(Some(loc)));
    }

    fn check_steps_value(&mut self, expr: &Expr) {
        match expr {
            Expr::List(steps) => {
                for step in &steps.elts {
                    self.check_step_expr(&step.node, step.line);
                }
            }
            Expr::ListComp(comp) => self.check_step_expr(&comp.elt.node, comp.elt.line),
            Expr::Paren(paren) => self.check_steps_value(&paren.expr.node),
            _ => {}
        }
    }

    fn check_config_entries(&mut self, items: &[NodeRef<ConfigEntry>]) {
        for item in items {
            if config_key(&item.node).as_deref() == Some("steps") {
                self.check_steps_value(&item.node.value.node);
            } else if let Expr::ConfigIfEntry(if_entry) = &item.node.value.node {
                self.check_config_if_entry(if_entry);
            }
        }
    }

    fn check_config_if_entry(&mut self, if_entry: &ConfigIfEntryExpr) {
        self.check_config_entries(&if_entry.items);
        if let Some(orelse) = &if_entry.orelse {
            match &orelse.node {
                Expr::Config(cfg) => self.check_config_entries(&cfg.items),
                Expr::ConfigIfEntry(nested) => self.check_config_if_entry(nested),
                _ => {}
            }
        }
    }
}

impl MutSelfWalker for FlowWalker<'_> {
    fn walk_schema_expr(&mut self, schema: &SchemaExpr) {
        if self
            .hierarchy
            .resolve_in(self.file, &schema.name.node.get_name())
            == Some(EntityKind::Flow)
            && let Expr::Config(cfg) = &schema.config.node
        {
            self.check_config_entries(&cfg.items);
        }
        self.walk_expr(&schema.config.node);
    }

    fn walk_config_expr(&mut self, config: &ConfigExpr) {
        for item in &config.items {
            self.walk_expr(&item.node.value.node);
        }
    }
}
