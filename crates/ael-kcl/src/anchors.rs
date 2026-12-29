//! In-memory KCL `Program` AST transforms run right before `kcl_runner::execute`.
//!
//! - [`add_missing_blocks`]: converts unbraced `ael.impl` constructor calls into `SchemaExpr`s
//!   with empty config blocks so KCL attributes failed `check`s to the authored line.
//! - [`instrument_program`]: declares private `__ael_loc?: str` and `__ael_ctor_id?: str` fields
//!   on `ael.Entity`, seals `__ael_ctor_id` on every core entity schema (and constructor-sealed
//!   extension subclasses), and stamps `__ael_loc = "<file>:<line>"` onto every entity
//!   instantiation across all authored modules (including comprehensions, lambdas, and `.ael/ext/`
//!   helpers).

use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ael_model::EntityKind;
use kcl_ast::ast::{
    self, AssignStmt, BasicType, CallExpr, ConfigEntry, ConfigEntryOperation, ConfigExpr, Expr,
    ExprContext, Identifier, Module, Node, NodeRef, Program, SchemaAttr, SchemaExpr, SchemaStmt,
    Stmt, StringLit, Target, Type,
};
use kcl_ast::walker::MutSelfMutWalker;

use crate::discovery::{schema_body_id_expr, single_str_ctor_arg};
use crate::layout::canonicalize_path;

const ATTR_LOC: &str = "__ael_loc";
const ATTR_CTOR_ID: &str = "__ael_ctor_id";

/// Turns every call of an `ael.impl` schema into a schema expression with an empty block.
pub(crate) fn add_missing_blocks(program: &Program) {
    let mut seen = BTreeSet::new();
    for module in program.modules.values() {
        if !seen.insert(Arc::as_ptr(module) as usize) {
            continue;
        }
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
        walk_expr_children(self, expr);
    }
}

fn walk_expr_children<'ctx, W: MutSelfMutWalker<'ctx> + ?Sized>(
    walker: &mut W,
    expr: &'ctx mut ast::Expr,
) {
    // An override cannot call the default method. Expressions that hold no other are left out.
    match expr {
        Expr::Unary(expr) => walker.walk_unary_expr(expr),
        Expr::Binary(expr) => walker.walk_binary_expr(expr),
        Expr::If(expr) => walker.walk_if_expr(expr),
        Expr::Selector(expr) => walker.walk_selector_expr(expr),
        Expr::Call(expr) => walker.walk_call_expr(expr),
        Expr::Paren(expr) => walker.walk_paren_expr(expr),
        Expr::Quant(expr) => walker.walk_quant_expr(expr),
        Expr::List(expr) => walker.walk_list_expr(expr),
        Expr::ListIfItem(expr) => walker.walk_list_if_item_expr(expr),
        Expr::ListComp(expr) => walker.walk_list_comp(expr),
        Expr::Starred(expr) => walker.walk_starred_expr(expr),
        Expr::DictComp(expr) => walker.walk_dict_comp(expr),
        Expr::ConfigIfEntry(expr) => walker.walk_config_if_entry_expr(expr),
        Expr::CompClause(expr) => walker.walk_comp_clause(expr),
        Expr::Schema(expr) => walker.walk_schema_expr(expr),
        Expr::Config(expr) => walker.walk_config_expr(expr),
        Expr::Check(expr) => walker.walk_check_expr(expr),
        Expr::Lambda(expr) => walker.walk_lambda_expr(expr),
        Expr::Subscript(expr) => walker.walk_subscript(expr),
        Expr::Keyword(expr) => walker.walk_keyword(expr),
        Expr::Compare(expr) => walker.walk_compare(expr),
        Expr::JoinedString(expr) => walker.walk_joined_string(expr),
        Expr::FormattedValue(expr) => walker.walk_formatted_value(expr),
        Expr::Target(_)
        | Expr::Identifier(_)
        | Expr::Arguments(_)
        | Expr::NumberLit(_)
        | Expr::StringLit(_)
        | Expr::NameConstantLit(_)
        | Expr::Missing(_) => {}
    }
}

/// Qualified schema key inside a loaded KCL `Program`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ProgramSchemaKey {
    pkg: String,
    name: String,
}

/// Instrument `program` in memory for exact runtime entity locations and airtight constructor
/// `id` sealing.
pub(crate) fn instrument_program(program: &Program, ael_dir: &Path) {
    let gen_dir_canon = canonical_path(&ael_dir.join(".gen"));
    let gen_ael_dir = gen_dir_canon.join("ael");

    let mod_pkg: BTreeMap<String, String> = program
        .pkgs
        .iter()
        .flat_map(|(pkg, keys)| keys.iter().map(move |key| (key.clone(), pkg.clone())))
        .collect();

    // Pass 1 (read-only): gather imports and schema declarations across all loaded modules.
    let mut ael_pkg: Option<String> = None;
    let mut loaded = Vec::new();
    let mut raw_schemas = Vec::new();
    let mut seen = BTreeSet::new();

    for (mod_key, module_arc) in &program.modules {
        if !seen.insert(Arc::as_ptr(module_arc) as usize) {
            continue;
        }
        let Ok(module) = module_arc.read() else {
            continue;
        };
        let canon = canonical_path(Path::new(&module.filename));
        let pkg = mod_pkg
            .get(mod_key)
            .cloned()
            .unwrap_or_else(|| mod_key.clone());
        let is_core_ael = canon.parent() == Some(gen_ael_dir.as_path());
        if is_core_ael {
            ael_pkg = Some(pkg.clone());
        }
        let mod_idx = loaded.len();
        let imports = module_imports(&module);
        for stmt in &module.body {
            if let Stmt::Schema(schema) = &stmt.node {
                let parent = schema
                    .parent_name
                    .as_ref()
                    .map(|p| (mod_idx, p.node.get_name()));
                raw_schemas.push((pkg.clone(), schema.name.node.clone(), parent));
            }
        }
        loaded.push((module_arc, canon, pkg, imports, is_core_ael));
    }

    let Some(ael_pkg) = ael_pkg else {
        return;
    };

    // Resolve parent links using each module's own import table.
    let mut schema_parents: BTreeMap<ProgramSchemaKey, Option<ProgramSchemaKey>> = BTreeMap::new();
    for (pkg, name, parent) in raw_schemas {
        let resolved_parent = parent.and_then(|(mod_idx, parent_name)| {
            let (_, _, mod_pkg, imports, _) = &loaded[mod_idx];
            resolve_schema_key(&parent_name, mod_pkg, imports)
        });
        schema_parents.insert(ProgramSchemaKey { pkg, name }, resolved_parent);
    }

    let entity_root = ProgramSchemaKey {
        pkg: ael_pkg,
        name: "Entity".to_owned(),
    };
    let entity_schemas: BTreeSet<ProgramSchemaKey> = schema_parents
        .keys()
        .filter(|key| *key != &entity_root && inherits_from(&schema_parents, key, &entity_root))
        .cloned()
        .collect();

    // Pass 2 (write): add private fields on `ael.Entity`, seal `__ael_ctor_id` on entity schemas,
    // and stamp `__ael_loc` onto every entity instantiation in non-`.gen/` modules.
    for (module_arc, canon, pkg, imports, is_core_ael) in loaded {
        let Ok(mut module) = module_arc.write() else {
            continue;
        };

        if is_core_ael {
            for stmt in &mut module.body {
                if let Stmt::Schema(schema) = &mut stmt.node {
                    if schema.name.node == "Entity" {
                        append_private_str_attr(&mut schema.body, &schema.name, ATTR_LOC);
                        append_private_str_attr(&mut schema.body, &schema.name, ATTR_CTOR_ID);
                    } else if EntityKind::from_schema_name(&schema.name.node).is_some() {
                        let rhs = ident_node("_id", &schema.name);
                        append_assign(&mut schema.body, &schema.name, ATTR_CTOR_ID, rhs);
                    }
                }
            }
            continue;
        }

        if canon.starts_with(&gen_dir_canon) {
            continue;
        }

        // Seal `__ael_ctor_id` on authored entity subclasses with constructor arguments.
        for stmt in &mut module.body {
            if let Stmt::Schema(schema) = &mut stmt.node {
                let key = ProgramSchemaKey {
                    pkg: pkg.clone(),
                    name: schema.name.node.clone(),
                };
                if entity_schemas.contains(&key) {
                    seal_subclass_ctor_id(schema);
                }
            }
        }

        let loc_file = canon.to_string_lossy().into_owned();
        let mut stamper = ProvenanceStamper {
            loc_file: &loc_file,
            pkg: &pkg,
            imports: &imports,
            entity_schemas: &entity_schemas,
        };
        stamper.walk_module(&mut module);
    }
}

fn canonical_path(path: &Path) -> PathBuf {
    canonicalize_path(path).unwrap_or_else(|_| path.to_path_buf())
}

fn module_imports(module: &Module) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for stmt in &module.body {
        if let Stmt::Import(import) = &stmt.node {
            let path = import.path.node.clone();
            let alias = import.asname.as_ref().map_or_else(
                || path.rsplit('.').next().unwrap_or(&path).to_owned(),
                |name| name.node.clone(),
            );
            map.insert(alias, path);
        }
    }
    map
}

fn resolve_schema_key(
    schema_name: &str,
    current_pkg: &str,
    imports: &BTreeMap<String, String>,
) -> Option<ProgramSchemaKey> {
    if let Some((alias, leaf)) = schema_name.split_once('.') {
        if leaf.contains('.') {
            return None;
        }
        let target_pkg = imports.get(alias)?;
        Some(ProgramSchemaKey {
            pkg: target_pkg.clone(),
            name: leaf.to_owned(),
        })
    } else {
        Some(ProgramSchemaKey {
            pkg: current_pkg.to_owned(),
            name: schema_name.to_owned(),
        })
    }
}

fn inherits_from(
    schemas: &BTreeMap<ProgramSchemaKey, Option<ProgramSchemaKey>>,
    start: &ProgramSchemaKey,
    target: &ProgramSchemaKey,
) -> bool {
    let mut cur = start;
    let mut visited = BTreeSet::new();
    while visited.insert(cur.clone()) {
        if cur == target {
            return true;
        }
        let Some(Some(parent)) = schemas.get(cur) else {
            return false;
        };
        cur = parent;
    }
    false
}

fn append_private_str_attr<U>(body: &mut Vec<NodeRef<Stmt>>, at: &Node<U>, name: &str) {
    let attr = SchemaAttr {
        doc: String::new(),
        name: node_at(name.to_owned(), at),
        op: None,
        value: None,
        is_optional: true,
        decorators: Vec::new(),
        ty: node_at(Type::Basic(BasicType::Str), at),
    };
    body.push(node_at(Stmt::SchemaAttr(attr), at));
}

fn ident_node<U>(name: &str, at: &Node<U>) -> NodeRef<Expr> {
    let ident = Identifier {
        names: vec![*node_at(name.to_owned(), at)],
        pkgpath: String::new(),
        ctx: ExprContext::Load,
    };
    node_at(Expr::Identifier(ident), at)
}

fn append_assign<U>(body: &mut Vec<NodeRef<Stmt>>, at: &Node<U>, name: &str, value: NodeRef<Expr>) {
    let target = Target {
        name: *node_at(name.to_owned(), at),
        paths: Vec::new(),
        pkgpath: String::new(),
    };
    let assign = AssignStmt {
        targets: vec![node_at(target, at)],
        value,
        ty: None,
    };
    body.push(node_at(Stmt::Assign(assign), at));
}

fn seal_subclass_ctor_id(schema: &mut SchemaStmt) {
    let rhs = schema_body_id_expr(schema)
        .cloned()
        .or_else(|| single_str_ctor_arg(schema).map(|arg| ident_node(&arg, &schema.name)));
    if let Some(rhs) = rhs {
        append_assign(&mut schema.body, &schema.name, ATTR_CTOR_ID, rhs);
    }
}

fn stamp_loc_entry(schema: &mut SchemaExpr, loc_file: &str) {
    let Expr::Config(cfg) = &mut schema.config.node else {
        return;
    };
    let loc_str = format!("{loc_file}:{}", schema.name.line);
    let key = ident_node(ATTR_LOC, &schema.name);
    let value = node_at(
        Expr::StringLit(StringLit {
            is_long_string: false,
            raw_value: format!("{loc_str:?}"),
            value: loc_str,
        }),
        &schema.name,
    );
    cfg.items.push(node_at(
        ConfigEntry {
            key: Some(key),
            value,
            operation: ConfigEntryOperation::Override,
            is_shorthand: false,
        },
        &schema.name,
    ));
}

struct ProvenanceStamper<'a> {
    loc_file: &'a str,
    pkg: &'a str,
    imports: &'a BTreeMap<String, String>,
    entity_schemas: &'a BTreeSet<ProgramSchemaKey>,
}

impl ProvenanceStamper<'_> {
    fn is_entity_name(&self, name: &str) -> bool {
        resolve_schema_key(name, self.pkg, self.imports)
            .is_some_and(|key| self.entity_schemas.contains(&key))
    }
}

impl<'ctx> MutSelfMutWalker<'ctx> for ProvenanceStamper<'_> {
    fn walk_schema_expr(&mut self, schema_expr: &'ctx mut SchemaExpr) {
        let name = schema_expr.name.node.get_name();
        if self.is_entity_name(&name) {
            stamp_loc_entry(schema_expr, self.loc_file);
        }
        for arg in &mut schema_expr.args {
            self.walk_expr(&mut arg.node);
        }
        for kw in &mut schema_expr.kwargs {
            self.walk_keyword(&mut kw.node);
        }
        self.walk_expr(&mut schema_expr.config.node);
    }

    fn walk_expr(&mut self, expr: &'ctx mut ast::Expr) {
        if let Expr::Call(call) = &mut *expr
            && let Expr::Identifier(ident) = &call.func.node
            && self.is_entity_name(&ident.get_name())
        {
            let name = ident.clone();
            *expr = Expr::Schema(with_empty_block(call, name));
        }
        walk_expr_children(self, expr);
    }
}
