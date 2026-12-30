//! Entries of `Flow.steps` that are not an `ael.Step`.
//!
//! KCL reports a wrong list element at the line of the field. The compiler finds the ones written
//! in the list, which include the text and the bare references of earlier versions, and reports
//! each at its own line.

use std::path::Path;

use ael_model::{Diagnostic, EntityKind, Rule, SourceLoc};
use kcl_ast::ast::{Expr, Keyword, NodeRef, SchemaExpr};
use kcl_ast::walker::MutSelfWalker;

use crate::discovery::SchemaHierarchy;
use crate::edge_args::{keyword, module_member, ref_constructor, string_literal, visit_config_key};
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

    fn step_arg_error(
        &self,
        args: &[NodeRef<Expr>],
        kwargs: &[NodeRef<Keyword>],
    ) -> Option<String> {
        if args.is_empty() && kwargs.is_empty() {
            return None;
        }
        let argument = args.first().map(|arg| &arg.node).or_else(|| {
            kwargs
                .first()
                .and_then(|kw| kw.node.value.as_ref().map(|v| &v.node))
        });
        let run = argument.and_then(|arg| self.reference(arg));
        let run = run.as_deref().unwrap_or("...");
        Some(format!(
            "`ael.Step` has no argument: write `ael.Step {{run = {run}}}`"
        ))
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
                if module_member(&schema.name.node, &self.ael_modules) != Some("Step") {
                    return;
                }
                let Some(message) = self.step_arg_error(&schema.args, &schema.kwargs) else {
                    return;
                };
                message
            }
            Expr::Call(call) => {
                if let Expr::Identifier(ident) = &call.func.node
                    && module_member(ident, &self.ael_modules) == Some("Step")
                {
                    let Some(message) = self.step_arg_error(&call.args, &call.keywords) else {
                        return;
                    };
                    message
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
}

impl MutSelfWalker for FlowWalker<'_> {
    fn walk_schema_expr(&mut self, schema: &SchemaExpr) {
        if self
            .hierarchy
            .resolve_in(self.file, &schema.name.node.get_name())
            == Some(EntityKind::Flow)
        {
            visit_config_key(&schema.config.node, "steps", &mut |entry| {
                self.check_steps_value(&entry.value.node);
            });
        }
        self.walk_expr(&schema.config.node);
    }
}
