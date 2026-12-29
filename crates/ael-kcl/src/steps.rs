//! Entries of `Flow.steps` that are not an `ael.Step`.
//!
//! KCL reports a wrong list element at the line of the field. The compiler finds the ones written
//! in the list, which include the text and the bare references of earlier versions, and reports
//! each at its own line.

use std::path::Path;

use ael_model::{Diagnostic, EntityKind, Rule, SourceLoc};
use kcl_ast::ast::{Expr, NodeRef, SchemaExpr};
use kcl_ast::walker::MutSelfWalker;

use crate::discovery::{SchemaHierarchy, find_config_value};
use crate::edge_args::{keyword, ref_constructor, string_literal};
use crate::layout::ParsedModule;

/// Report every entry of a literal `steps` list in `parsed` that is a text or a reference, and
/// every `ael.Step` that takes its reference as an argument.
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

    fn step_arg_hint(&self, argument: &Expr) -> String {
        let run = self.reference(argument);
        let run = run.as_deref().unwrap_or("...");
        format!("`ael.Step` has no argument: write `ael.Step {{run = {run}}}`")
    }

    fn check(&mut self, step: &NodeRef<Expr>) {
        let message = match &step.node {
            Expr::StringLit(_) | Expr::JoinedString(_) => {
                "a step is an `ael.Step`: write `ael.Step {action = \"...\"}` around the text"
                    .to_owned()
            }
            Expr::Schema(schema) => {
                let is_step = self.is_ael_step(&schema.name.node.names);
                let Some(argument) = schema
                    .args
                    .first()
                    .or_else(|| {
                        schema
                            .kwargs
                            .iter()
                            .find(|k| k.node.arg.node.get_name() == "exec")
                            .and_then(|k| k.node.value.as_ref())
                    })
                    .filter(|_| is_step)
                else {
                    return;
                };
                self.step_arg_hint(&argument.node)
            }
            Expr::Call(call) => {
                if let Expr::Identifier(ident) = &call.func.node
                    && self.is_ael_step(&ident.names)
                {
                    let Some(argument) = call.args.first().or_else(|| keyword(call, "exec")) else {
                        return;
                    };
                    self.step_arg_hint(&argument.node)
                } else {
                    let Some(run) = self.reference(&step.node) else {
                        return;
                    };
                    format!("a step is an `ael.Step`: write `ael.Step {{run = {run}}}`")
                }
            }
            _ => return,
        };
        let loc = SourceLoc {
            file: self.file.to_path_buf(),
            line: step.line,
        };
        self.diagnostics
            .push(Diagnostic::new(Rule::SpecSchema, message).with_loc(Some(loc)));
    }
}

impl MutSelfWalker for FlowWalker<'_> {
    fn walk_schema_expr(&mut self, schema: &SchemaExpr) {
        if self.hierarchy.resolve(&schema.name.node.get_name()) == Some(EntityKind::Flow)
            && let Some(Expr::List(steps)) = find_config_value(&schema.config.node, "steps")
        {
            for step in &steps.elts {
                self.check(step);
            }
        }
        self.walk_expr(&schema.config.node);
    }
}
