//! Config blocks for `ael.impl` constructors written without one, such as `impl.Symbol("run")`.
//!
//! KCL takes the authored position of a failed `check` from the config block of the constructor.
//! The parser yields a plain call for a constructor without a block, so KCL would report only the
//! line of the `check` in the generated schema. An empty block evaluates to the same value.

use std::mem;

use kcl_ast::ast::{
    self, CallExpr, ConfigExpr, Expr, Identifier, Module, Node, Program, SchemaExpr, Stmt,
};
use kcl_ast::walker::MutSelfMutWalker;

/// Turns every call of an `ael.impl` schema into a schema expression with an empty block.
pub(crate) fn add_missing_blocks(program: &Program) {
    for module in program.modules.values() {
        let Ok(mut module) = module.write() else {
            continue;
        };
        let aliases = impl_aliases(&module);
        if !aliases.is_empty() {
            BlockInserter { aliases }.walk_module(&mut module);
        }
    }
}

/// Names under which `module` imports `ael.impl`.
fn impl_aliases(module: &Module) -> Vec<String> {
    module
        .body
        .iter()
        .filter_map(|stmt| match &stmt.node {
            Stmt::Import(import) if import.rawpath == "ael.impl" => Some(import.name.clone()),
            _ => None,
        })
        .collect()
}

struct BlockInserter {
    aliases: Vec<String>,
}

impl BlockInserter {
    /// Whether `func` names a schema of `ael.impl`. Schema names start with a capital.
    fn is_schema(&self, func: &Expr) -> bool {
        matches!(func, Expr::Identifier(ident)
            if matches!(ident.names.as_slice(), [module, schema]
                if self.aliases.contains(&module.node)
                    && schema.node.starts_with(|c: char| c.is_ascii_uppercase())))
    }
}

/// Wraps `node` at the source position of `at`.
fn node_at<T, U>(node: T, at: &Node<U>) -> Box<Node<T>> {
    Box::new(Node::new(
        node,
        at.filename.clone(),
        at.line,
        at.column,
        at.end_line,
        at.end_column,
    ))
}

fn with_empty_block(call: &mut CallExpr, name: Identifier) -> SchemaExpr {
    SchemaExpr {
        name: node_at(name, &call.func),
        args: mem::take(&mut call.args),
        kwargs: mem::take(&mut call.keywords),
        config: node_at(Expr::Config(ConfigExpr { items: Vec::new() }), &call.func),
    }
}

impl<'ctx> MutSelfMutWalker<'ctx> for BlockInserter {
    fn walk_expr(&mut self, expr: &'ctx mut ast::Expr) {
        if let Expr::Call(call) = &mut *expr
            && self.is_schema(&call.func.node)
            && let Expr::Identifier(name) = &call.func.node
        {
            let name = name.clone();
            *expr = Expr::Schema(with_empty_block(call, name));
        }
        // An override cannot call the default method. Expressions that hold no other are left out.
        match expr {
            Expr::Unary(expr) => self.walk_unary_expr(expr),
            Expr::Binary(expr) => self.walk_binary_expr(expr),
            Expr::If(expr) => self.walk_if_expr(expr),
            Expr::Selector(expr) => self.walk_selector_expr(expr),
            Expr::Call(expr) => self.walk_call_expr(expr),
            Expr::Paren(expr) => self.walk_paren_expr(expr),
            Expr::Quant(expr) => self.walk_quant_expr(expr),
            Expr::List(expr) => self.walk_list_expr(expr),
            Expr::ListIfItem(expr) => self.walk_list_if_item_expr(expr),
            Expr::ListComp(expr) => self.walk_list_comp(expr),
            Expr::Starred(expr) => self.walk_starred_expr(expr),
            Expr::DictComp(expr) => self.walk_dict_comp(expr),
            Expr::ConfigIfEntry(expr) => self.walk_config_if_entry_expr(expr),
            Expr::CompClause(expr) => self.walk_comp_clause(expr),
            Expr::Schema(expr) => self.walk_schema_expr(expr),
            Expr::Config(expr) => self.walk_config_expr(expr),
            Expr::Check(expr) => self.walk_check_expr(expr),
            Expr::Lambda(expr) => self.walk_lambda_expr(expr),
            Expr::Subscript(expr) => self.walk_subscript(expr),
            Expr::Keyword(expr) => self.walk_keyword(expr),
            Expr::Compare(expr) => self.walk_compare(expr),
            Expr::JoinedString(expr) => self.walk_joined_string(expr),
            Expr::FormattedValue(expr) => self.walk_formatted_value(expr),
            Expr::Target(_)
            | Expr::Identifier(_)
            | Expr::Arguments(_)
            | Expr::NumberLit(_)
            | Expr::StringLit(_)
            | Expr::NameConstantLit(_)
            | Expr::Missing(_) => {}
        }
    }
}
