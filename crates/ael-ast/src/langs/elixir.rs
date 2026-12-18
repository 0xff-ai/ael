//! Elixir (`*.ex`, `*.exs`) declarations, module references, and alias resolution.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

use crate::index::ImportResolveCtx;
use crate::langs::LanguageSpec;
use crate::model::{
    DeclKind, ImportRef, LanguageId, LineSpan, ResolvedImportTarget, SymbolDetails, SymbolSpan,
};
use crate::query::{
    DeclSpec, SpanBuilder, compile_query, normalize_whitespace, parse_tree, path_is_test_or_bench,
    path_module_parts, strip_quotes,
};

const SYMBOLS_SCM: &str = include_str!("../../queries/elixir/symbols.scm");
static QUERY: LazyLock<Query> =
    LazyLock::new(|| compile_query(&tree_sitter_elixir::LANGUAGE.into(), SYMBOLS_SCM));

const FUNCTION_TARGETS: &[&str] = &[
    "def",
    "defp",
    "defmacro",
    "defmacrop",
    "defdelegate",
    "defguard",
    "defguardp",
    "defn",
    "defnp",
];

const MODULE_TARGETS: &[&str] = &["defmodule", "defprotocol", "defimpl"];

const DIRECTIVE_TARGETS: &[&str] = &["alias", "import", "require", "use"];

/// Tree-sitter language adapter for Elixir (`*.ex`, `*.exs`).
#[derive(Debug, Default, Clone, Copy)]
pub struct ElixirLang;

impl LanguageSpec for ElixirLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::Elixir
    }

    fn ts_language(&self, _path: &Path) -> Language {
        tree_sitter_elixir::LANGUAGE.into()
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        extract_elixir_symbols(path, source, tree)
    }

    fn resolve_import(&self, ctx: &ImportResolveCtx<'_>, import: &ImportRef) -> Vec<String> {
        self.resolve_import_detailed(ctx, import)
            .into_iter()
            .map(|target| target.file)
            .collect()
    }

    fn resolve_import_detailed(
        &self,
        ctx: &ImportResolveCtx<'_>,
        import: &ImportRef,
    ) -> Vec<ResolvedImportTarget> {
        let ImportRef::ElixirModule { path } = import else {
            return Vec::new();
        };
        ctx.index
            .elixir_modules
            .resolve(path)
            .into_iter()
            .map(|file| ResolvedImportTarget {
                file,
                via_reexport: None,
            })
            .collect()
    }
}

#[derive(Debug, Default)]
struct AliasScopes {
    aliases: BTreeMap<Option<usize>, BTreeMap<String, String>>,
    directives: BTreeMap<Option<usize>, BTreeSet<String>>,
    module_scopes: BTreeMap<usize, Vec<String>>,
    synthetic_seen: BTreeSet<String>,
}

impl AliasScopes {
    fn lookup_alias(&self, chain: &[usize], name: &str) -> Option<String> {
        chain
            .iter()
            .rev()
            .map(|&scope| Some(scope))
            .chain(std::iter::once(None))
            .find_map(|scope| self.aliases.get(&scope)?.get(name).cloned())
    }

    fn insert_alias(&mut self, chain: &[usize], name: String, module: String) {
        if !name.is_empty() && !module.is_empty() {
            self.aliases
                .entry(chain.last().copied())
                .or_default()
                .insert(name, module);
        }
    }

    fn insert_directive(&mut self, chain: &[usize], module: String) {
        if !module.is_empty() {
            self.directives
                .entry(chain.last().copied())
                .or_default()
                .insert(module);
        }
    }

    fn has_directive(&self, chain: &[usize], module: &str) -> bool {
        chain
            .iter()
            .rev()
            .map(|&scope| Some(scope))
            .chain(std::iter::once(None))
            .any(|scope| {
                self.directives
                    .get(&scope)
                    .is_some_and(|modules| modules.contains(module))
            })
    }

    fn current_modules(&self, node: Node<'_>, src: &[u8]) -> Vec<String> {
        let mut cursor = node.parent();
        while let Some(parent) = cursor {
            if parent.kind() == "call"
                && call_target_text(parent, src).is_some_and(|t| MODULE_TARGETS.contains(&t))
                && let Some(modules) = self.module_scopes.get(&parent.start_byte())
            {
                return modules.clone();
            }
            cursor = parent.parent();
        }
        Vec::new()
    }
}

#[derive(Debug, Clone)]
struct FunctionClause {
    index: usize,
    module_path: String,
    qualified: String,
    is_public: bool,
    arity: usize,
}

#[derive(Clone, Copy)]
enum EventKind {
    Call,
    Attribute,
    AliasRef,
}

fn extract_elixir_symbols(path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
    let file_module = path_module_parts(path, &["ex", "exs"]).join("::");
    let is_test_file = path_is_test_or_bench(path);
    let mut out = SpanBuilder::new(path, file_module.clone(), source);
    let src = source.as_bytes();
    let query = &*QUERY;

    let mut events: Vec<(usize, EventKind, Node<'_>)> = Vec::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, tree.root_node(), src);
    while let Some(m) = matches.next() {
        for capture in m.captures() {
            let name = query.capture_names()[capture.index as usize];
            match name {
                "call" => events.push((capture.node.start_byte(), EventKind::Call, capture.node)),
                "attribute" => {
                    if capture
                        .node
                        .utf8_text(src)
                        .is_ok_and(|text| text.trim_start().starts_with('@'))
                    {
                        events.push((
                            capture.node.start_byte(),
                            EventKind::Attribute,
                            capture.node,
                        ));
                    }
                }
                "alias_ref" => {
                    events.push((capture.node.start_byte(), EventKind::AliasRef, capture.node))
                }
                _ => {}
            }
        }
    }
    events.sort_by_key(|(start, kind, node)| {
        let order = match kind {
            EventKind::Call => 0,
            EventKind::Attribute => 1,
            EventKind::AliasRef => 2,
        };
        (*start, order, node.end_byte())
    });

    let mut env = AliasScopes::default();
    let mut clauses = Vec::new();

    for (_, kind, node) in events {
        match kind {
            EventKind::Call => {
                process_call(
                    node,
                    src,
                    &file_module,
                    is_test_file,
                    &mut env,
                    &mut out,
                    &mut clauses,
                );
            }
            EventKind::Attribute => {
                process_attribute(node, src, &file_module, is_test_file, &env, &mut out)
            }
            EventKind::AliasRef => process_alias_ref(node, src, &mut env, &mut out),
        }
    }

    let mut spans = out.finish();
    merge_function_clauses(&mut spans, &clauses);
    spans.sort_by_key(SymbolSpan::start_line);
    spans
}

fn process_call(
    call: Node<'_>,
    src: &[u8],
    file_module: &str,
    is_test_file: bool,
    env: &mut AliasScopes,
    out: &mut SpanBuilder<'_>,
    clauses: &mut Vec<FunctionClause>,
) {
    let Some(target) = call_target_text(call, src) else {
        return;
    };
    if FUNCTION_TARGETS.contains(&target) {
        if inside_function_body(call, src) {
            return;
        }
        let modules = {
            let current = env.current_modules(call, src);
            if current.is_empty() {
                vec![file_module.to_owned()]
            } else {
                current
            }
        };
        let Some(arguments) = call_arguments(call) else {
            return;
        };
        let Some(first) = first_named_child(arguments) else {
            return;
        };
        let Some(name_node) = function_name_node(first, src) else {
            return;
        };
        let Ok(name) = name_node.utf8_text(src) else {
            return;
        };
        if !valid_identifier(name) {
            return;
        }
        let signature = function_signature(call, arguments, src);
        let is_public = !is_test_file
            && matches!(
                target,
                "def" | "defmacro" | "defdelegate" | "defguard" | "defn"
            );
        let arity = function_arity(first, src);
        for module_path in modules {
            let index = out.spans_mut().len();
            out.push_decl(
                DeclSpec::new(call, DeclKind::Function, name)
                    .module_path(module_path.clone())
                    .public(is_public)
                    .signature(signature.clone()),
            );
            clauses.push(FunctionClause {
                index,
                module_path,
                qualified: name.to_owned(),
                is_public,
                arity,
            });
        }
    } else if target == "test" && is_test_file {
        if !inside_function_body(call, src) {
            push_test_call(out, call, src, file_module, env);
        }
    } else if DIRECTIVE_TARGETS.contains(&target) {
        process_directive(call, target, src, env, out);
    } else if MODULE_TARGETS.contains(&target) {
        process_module(call, target, src, file_module, is_test_file, env, out);
    }
}

fn process_directive(
    call: Node<'_>,
    target: &str,
    src: &[u8],
    env: &mut AliasScopes,
    out: &mut SpanBuilder<'_>,
) {
    let chain = scope_chain(call, src);
    let outer = env.current_modules(call, src).first().cloned();
    let Some(arguments) = call_arguments(call) else {
        return;
    };
    let Some(first) = first_named_child(arguments) else {
        return;
    };
    let local_override = named_child_kind(arguments, "keywords")
        .and_then(|keywords| keywords_pair_value(keywords, "as", src))
        .and_then(|value| value.utf8_text(src).ok())
        .map(str::trim)
        .filter(|name| valid_identifier(name))
        .map(str::to_owned);
    let targets = module_targets(first, outer.as_deref(), src).unwrap_or_default();
    if targets.is_empty() {
        return;
    }
    for (segments, multi) in targets {
        let module = resolve_target_segments(&segments, &chain, env);
        if module.is_empty() {
            continue;
        }
        let path = dotted_module(&module);
        out.push_import(call, path.clone(), ImportRef::ElixirModule { path });
        env.insert_directive(&chain, module.clone());
        match target {
            "alias" => {
                let local = if !multi && let Some(local) = &local_override {
                    local.clone()
                } else {
                    last_segment(&module).to_owned()
                };
                env.insert_alias(&chain, local, module);
            }
            "require" => {
                if let Some(local) = &local_override
                    && !multi
                {
                    env.insert_alias(&chain, local.clone(), module);
                }
            }
            _ => {}
        }
    }
}

fn process_module(
    call: Node<'_>,
    target: &str,
    src: &[u8],
    file_module: &str,
    is_test_file: bool,
    env: &mut AliasScopes,
    out: &mut SpanBuilder<'_>,
) {
    let outer = env.current_modules(call, src).first().cloned();
    let chain = scope_chain(call, src);
    if target == "defimpl" {
        let mut names =
            defimpl_module_names(call, outer.as_deref(), &chain, env, src).unwrap_or_default();
        if names.is_empty()
            && let Some(parent) = &outer
        {
            names.push(parent.clone());
        }
        if names.is_empty() {
            return;
        }
        env.module_scopes.insert(call.start_byte(), names.clone());
        for full in names {
            let name = last_segment(&full).to_owned();
            out.push_module(
                call,
                outer.clone().unwrap_or_default(),
                &name,
                full,
                !is_test_file,
            );
        }
    } else if let Some(full) = module_definition_name(call, outer.as_deref(), src) {
        let name = last_segment(&full).to_owned();
        env.module_scopes
            .insert(call.start_byte(), vec![full.clone()]);
        out.push_module(call, outer.unwrap_or_default(), &name, full, !is_test_file);
    } else {
        let fallback = outer.clone().unwrap_or_else(|| file_module.to_owned());
        env.module_scopes.insert(call.start_byte(), vec![fallback]);
    }
}

fn process_attribute(
    node: Node<'_>,
    src: &[u8],
    file_module: &str,
    is_test_file: bool,
    env: &AliasScopes,
    out: &mut SpanBuilder<'_>,
) {
    let Some((name, signature)) = type_alias(node, src) else {
        return;
    };
    let current = env
        .current_modules(node, src)
        .into_iter()
        .next()
        .unwrap_or_else(|| file_module.to_owned());
    let public = !is_test_file && !attr_text(node, src).starts_with("@typep");
    out.push_decl(
        DeclSpec::new(node, DeclKind::TypeAlias, name)
            .module_path(current)
            .public(public)
            .signature(Some(signature)),
    );
}

fn process_alias_ref(node: Node<'_>, src: &[u8], env: &mut AliasScopes, out: &mut SpanBuilder<'_>) {
    if is_skipped_directive_alias(node, src) {
        return;
    }
    let chain = scope_chain(node, src);
    let outer = env.current_modules(node, src).first().cloned();
    let current_modules = env.current_modules(node, src);
    let mut internals = Vec::new();
    if let Some(dot) = module_dot_parent(node, src) {
        if let Some(targets) = module_targets(dot, outer.as_deref(), src) {
            for (segments, _) in targets {
                let module = if is_absolute_name_expr(dot, src) {
                    strip_elixir_prefix(segments).join("::")
                } else {
                    resolve_target_segments(&segments, &chain, env)
                };
                if !module.is_empty() {
                    internals.push(module);
                }
            }
        }
    } else if let Some(segments) = module_segments(node, src) {
        let module = resolve_target_segments(&segments, &chain, env);
        if !module.is_empty() {
            internals.push(module);
        }
    }
    for module in internals {
        if env.has_directive(&chain, &module)
            || current_modules.iter().any(|current| current == &module)
            || !env.synthetic_seen.insert(module.clone())
        {
            continue;
        }
        let path = dotted_module(&module);
        out.push_import(node, path.clone(), ImportRef::ElixirModule { path });
    }
}

/// Indexed declarations of Elixir modules (`defmodule`, `defprotocol`, `defimpl`) by canonical
/// module name. Multiple providers are retained because Mix compile paths are unknown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModuleIndex {
    providers: BTreeMap<String, BTreeSet<String>>,
}

impl ModuleIndex {
    pub(crate) fn insert(&mut self, file: &str, spans: &[SymbolSpan]) {
        for module in module_names(spans) {
            self.providers
                .entry(module.to_owned())
                .or_default()
                .insert(file.to_owned());
        }
    }

    pub(crate) fn remove(&mut self, file: &str, spans: &[SymbolSpan]) {
        for module in module_names(spans) {
            if let Some(files) = self.providers.get_mut(module) {
                files.remove(file);
                if files.is_empty() {
                    self.providers.remove(module);
                }
            }
        }
    }

    pub(crate) fn resolve(&self, module: &str) -> Vec<String> {
        let key = canonical_module_path(module);
        self.providers
            .get(&key)
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    }
}

fn module_names(spans: &[SymbolSpan]) -> impl Iterator<Item = &str> {
    spans
        .iter()
        .filter(|span| span.is_module() && span.qualified != span.module_path)
        .map(|span| span.qualified.as_str())
}

/// Build manifest metadata parsed from a `mix.exs` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MixManifest {
    app: Option<String>,
}

impl MixManifest {
    pub(crate) fn parse(source: &str) -> Self {
        Self {
            app: mix_app_name(source),
        }
    }

    pub(crate) fn app_name(&self) -> Option<&str> {
        self.app.as_deref()
    }
}

/// Extract the `app: :name` atom from a `mix.exs` `def project` function.
pub fn mix_app_name(source: &str) -> Option<String> {
    let language: Language = tree_sitter_elixir::LANGUAGE.into();
    let tree = parse_tree(&language, source)?;
    let src = source.as_bytes();
    let mut attributes = BTreeMap::new();
    collect_mix_attributes(tree.root_node(), src, &mut attributes);
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if node.kind() == "call"
            && is_project_definition(node, src)
            && let Some(app) = project_app_pair(node, src, &attributes)
        {
            return Some(app);
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    None
}

fn is_project_definition(node: Node<'_>, src: &[u8]) -> bool {
    if call_target_text(node, src) != Some("def") && call_target_text(node, src) != Some("defp") {
        return false;
    }
    let Some(arguments) = call_arguments(node) else {
        return false;
    };
    let Some(first) = first_named_child(arguments) else {
        return false;
    };
    function_name_node(first, src).and_then(|name| name.utf8_text(src).ok()) == Some("project")
}

fn project_app_pair(
    def_call: Node<'_>,
    src: &[u8],
    attributes: &BTreeMap<String, String>,
) -> Option<String> {
    let mut stack = vec![def_call];
    while let Some(node) = stack.pop() {
        if node.kind() == "pair"
            && let Some(key) = node.child_by_field_name("key")
            && key
                .utf8_text(src)
                .ok()
                .is_some_and(|key| key.trim().trim_end_matches(':').trim() == "app")
            && let Some(value) = node.child_by_field_name("value")
            && let Some(app) = mix_atom_or_attribute(value, src, attributes)
        {
            return Some(app);
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    None
}

fn mix_atom_or_attribute(
    node: Node<'_>,
    src: &[u8],
    attributes: &BTreeMap<String, String>,
) -> Option<String> {
    match node.kind() {
        "atom" => node
            .utf8_text(src)
            .ok()?
            .strip_prefix(':')
            .filter(|name| !name.is_empty())
            .map(str::to_owned),
        "unary_operator" => {
            let text = node.utf8_text(src).ok()?.trim();
            let attr = text.strip_prefix('@')?.trim();
            attributes.get(attr).cloned()
        }
        _ => None,
    }
}

fn collect_mix_attributes(root: Node<'_>, src: &[u8], out: &mut BTreeMap<String, String>) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.kind() == "unary_operator"
            && node
                .utf8_text(src)
                .is_ok_and(|text| text.trim_start().starts_with('@'))
            && let Some(operand) = node.child_by_field_name("operand")
            && operand.kind() == "call"
            && let Some(attr) = call_target_text(operand, src)
            && let Some(arguments) = call_arguments(operand)
            && let Some(first) = first_named_child(arguments)
            && let Some(atom) = mix_atom_or_attribute(first, src, out)
        {
            out.insert(attr.to_owned(), atom);
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
}

fn call_target_node<'a>(call: Node<'a>) -> Option<Node<'a>> {
    call.child_by_field_name("target")
}

fn call_target_text<'a>(call: Node<'_>, src: &'a [u8]) -> Option<&'a str> {
    let target = call_target_node(call)?;
    if target.kind() == "identifier" {
        target.utf8_text(src).ok()
    } else {
        None
    }
}

fn call_arguments<'a>(call: Node<'a>) -> Option<Node<'a>> {
    named_child_kind(call, "arguments")
}

fn call_do_block<'a>(call: Node<'a>) -> Option<Node<'a>> {
    named_child_kind(call, "do_block")
}

fn named_child_kind<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|child| child.kind() == kind)
}

fn first_named_child(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|child| child.kind() != "comment")
}

fn scope_chain(node: Node<'_>, src: &[u8]) -> Vec<usize> {
    let mut chain = Vec::new();
    let mut cursor = node.parent();
    while let Some(parent) = cursor {
        if parent.kind() == "call"
            && call_target_text(parent, src).is_some_and(is_scope_call_target)
        {
            chain.push(parent.start_byte());
        }
        cursor = parent.parent();
    }
    chain.reverse();
    chain
}

fn is_scope_call_target(target: &str) -> bool {
    MODULE_TARGETS.contains(&target)
        || FUNCTION_TARGETS.contains(&target)
        || matches!(target, "test" | "describe")
}

fn function_name_node<'a>(node: Node<'a>, src: &[u8]) -> Option<Node<'a>> {
    match node.kind() {
        "identifier" => Some(node),
        "call" => call_target_node(node).filter(|target| target.kind() == "identifier"),
        "binary_operator"
            if node
                .child_by_field_name("operator")
                .and_then(|operator| operator.utf8_text(src).ok())
                == Some("when") =>
        {
            node.child_by_field_name("left")
                .and_then(|left| function_name_node(left, src))
        }
        _ => None,
    }
}

fn function_arity(first: Node<'_>, src: &[u8]) -> usize {
    let call = match first.kind() {
        "call" => Some(first),
        "binary_operator"
            if first
                .child_by_field_name("operator")
                .and_then(|operator| operator.utf8_text(src).ok())
                == Some("when") =>
        {
            first
                .child_by_field_name("left")
                .filter(|left| left.kind() == "call")
        }
        _ => None,
    };
    let Some(call) = call else {
        return 0;
    };
    call_arguments(call).map_or(0, |arguments| {
        let mut cursor = arguments.walk();
        arguments
            .named_children(&mut cursor)
            .filter(|child| child.kind() != "comment")
            .count()
    })
}

fn valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '?' | '!'))
}

fn attr_text<'a>(node: Node<'_>, src: &'a [u8]) -> &'a str {
    node.utf8_text(src).unwrap_or("").trim_start()
}

fn type_alias<'a>(node: Node<'_>, src: &'a [u8]) -> Option<(&'a str, String)> {
    if !attr_text(node, src).starts_with('@') {
        return None;
    }
    let operand = node.child_by_field_name("operand")?;
    if operand.kind() != "call" {
        return None;
    }
    let attr = call_target_text(operand, src)?;
    if !matches!(attr, "type" | "typep" | "opaque") {
        return None;
    }
    let arguments = call_arguments(operand)?;
    let first = first_named_child(arguments)?;
    if first.kind() != "binary_operator" {
        return None;
    }
    let left = first.child_by_field_name("left")?;
    let name_node = match left.kind() {
        "identifier" => left,
        "call" => call_target_node(left).filter(|target| target.kind() == "identifier")?,
        _ => return None,
    };
    let name = name_node.utf8_text(src).ok()?;
    if !valid_identifier(name) {
        return None;
    }
    let signature = normalize_whitespace(node.utf8_text(src).ok()?);
    Some((name, signature))
}

fn function_signature(call: Node<'_>, arguments: Node<'_>, src: &[u8]) -> Option<String> {
    let boundary = call_do_block(call)
        .map(|block| block.start_byte())
        .or_else(|| {
            named_child_kind(arguments, "keywords").and_then(|keywords| {
                keywords_has_pair(keywords, "do", src).then_some(keywords.start_byte())
            })
        });
    let end = boundary.unwrap_or(call.end_byte());
    let header = std::str::from_utf8(&src[call.start_byte()..end]).ok()?;
    let cleaned = normalize_whitespace(
        header
            .trim()
            .trim_end_matches([';', ',', ' ', '\t', '\n', '\r']),
    );
    (!cleaned.is_empty()).then_some(cleaned)
}

fn keywords_has_pair(keywords: Node<'_>, expected: &str, src: &[u8]) -> bool {
    let mut cursor = keywords.walk();
    keywords.named_children(&mut cursor).any(|pair| {
        pair.kind() == "pair"
            && pair
                .child_by_field_name("key")
                .and_then(|key| key.utf8_text(src).ok())
                .is_some_and(|key| key.trim().trim_end_matches(':').trim() == expected)
    })
}

fn keywords_pair_value<'a>(node: Node<'a>, expected: &str, src: &[u8]) -> Option<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).find_map(|pair| {
        if pair.kind() != "pair" {
            return None;
        }
        let key = pair.child_by_field_name("key")?;
        let key = key.utf8_text(src).ok()?.trim().trim_end_matches(':').trim();
        if key == expected {
            pair.child_by_field_name("value")
        } else {
            None
        }
    })
}

fn module_segments(node: Node<'_>, src: &[u8]) -> Option<Vec<String>> {
    if node.kind() != "alias" {
        return None;
    }
    let text = node.utf8_text(src).ok()?;
    let segments: Vec<String> = text
        .split('.')
        .map(|part| part.trim().to_owned())
        .filter(|part| !part.is_empty())
        .collect();
    (!segments.is_empty()).then_some(segments)
}

/// Parse a module expression (`Alias`, `__MODULE__.Child`, `Base.{One, Two}`) into one or more
/// raw module segment paths.
fn module_targets(
    node: Node<'_>,
    current_module: Option<&str>,
    src: &[u8],
) -> Option<Vec<(Vec<String>, bool)>> {
    match node.kind() {
        "alias" => Some(vec![(module_segments(node, src)?, false)]),
        "identifier" if node.utf8_text(src).ok()? == "__MODULE__" => {
            let current = current_module?;
            Some(vec![(
                current.split("::").map(str::to_owned).collect::<Vec<_>>(),
                false,
            )])
        }
        "dot" => {
            let left = node.child_by_field_name("left")?;
            let right = node.child_by_field_name("right")?;
            let mut base = single_module_target(left, current_module, src)?;
            match right.kind() {
                "alias" => {
                    base.extend(module_segments(right, src)?);
                    Some(vec![(base, false)])
                }
                "tuple" => collect_tuple_targets(right, &base, current_module, src),
                _ => None,
            }
        }
        "tuple" => collect_tuple_targets(node, &[], current_module, src),
        _ => None,
    }
}

fn collect_tuple_targets(
    tuple: Node<'_>,
    base: &[String],
    current_module: Option<&str>,
    src: &[u8],
) -> Option<Vec<(Vec<String>, bool)>> {
    let mut targets = Vec::new();
    let mut cursor = tuple.walk();
    for child in tuple.named_children(&mut cursor) {
        if child.kind() == "comment" {
            continue;
        }
        let child_targets = module_targets(child, current_module, src)?;
        for (segments, _) in child_targets {
            let mut combined = base.to_vec();
            combined.extend(segments);
            targets.push((combined, true));
        }
    }
    (!targets.is_empty()).then_some(targets)
}

fn single_module_target(
    node: Node<'_>,
    current_module: Option<&str>,
    src: &[u8],
) -> Option<Vec<String>> {
    let mut targets = module_targets(node, current_module, src)?;
    if targets.len() == 1 && !targets[0].1 {
        Some(targets.remove(0).0)
    } else {
        None
    }
}

fn is_absolute_name_expr(node: Node<'_>, src: &[u8]) -> bool {
    match node.kind() {
        "alias" => node
            .utf8_text(src)
            .ok()
            .is_some_and(|text| text.split('.').next().map(str::trim) == Some("Elixir")),
        "identifier" => node.utf8_text(src).ok() == Some("__MODULE__"),
        "dot" => node
            .child_by_field_name("left")
            .is_some_and(|left| is_absolute_name_expr(left, src)),
        _ => false,
    }
}

fn strip_elixir_prefix(mut segments: Vec<String>) -> Vec<String> {
    if segments.first().map(String::as_str) == Some("Elixir") {
        segments.remove(0);
    }
    segments
}

fn resolve_target_segments(segments: &[String], chain: &[usize], env: &AliasScopes) -> String {
    let Some((first, rest)) = segments.split_first() else {
        return String::new();
    };
    if first == "Elixir" {
        return rest.join("::");
    }
    if let Some(mapped) = env.lookup_alias(chain, first) {
        if rest.is_empty() {
            mapped
        } else {
            format!("{mapped}::{}", rest.join("::"))
        }
    } else {
        segments.join("::")
    }
}

fn resolve_target_node(
    node: Node<'_>,
    outer: Option<&str>,
    chain: &[usize],
    env: &AliasScopes,
    src: &[u8],
) -> Option<String> {
    let segments = single_module_target(node, outer, src)?;
    let module = if is_absolute_name_expr(node, src) {
        strip_elixir_prefix(segments).join("::")
    } else {
        resolve_target_segments(&segments, chain, env)
    };
    (!module.is_empty()).then_some(module)
}

fn dotted_module(internal: &str) -> String {
    internal.replace("::", ".")
}

fn last_segment(internal: &str) -> &str {
    internal.rsplit("::").next().unwrap_or(internal)
}

/// Canonical module name key (`MyApp.Billing` and `Elixir.MyApp.Billing` both become
/// `MyApp::Billing`).
pub(crate) fn canonical_module_path(path: &str) -> String {
    let mut segments: Vec<&str> = path
        .split('.')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.first() == Some(&"Elixir") {
        segments.remove(0);
    }
    segments.join("::")
}

fn module_definition_name(call: Node<'_>, outer: Option<&str>, src: &[u8]) -> Option<String> {
    let arguments = call_arguments(call)?;
    let first = first_named_child(arguments)?;
    let absolute = is_absolute_name_expr(first, src);
    let segments = single_module_target(first, outer, src)?;
    let segments = strip_elixir_prefix(segments);
    if segments.is_empty() {
        return None;
    }
    let child = segments.join("::");
    Some(if absolute {
        child
    } else if let Some(parent) = outer {
        format!("{parent}::{child}")
    } else {
        child
    })
}

fn defimpl_module_names(
    call: Node<'_>,
    outer: Option<&str>,
    chain: &[usize],
    env: &AliasScopes,
    src: &[u8],
) -> Option<Vec<String>> {
    let arguments = call_arguments(call)?;
    let first = first_named_child(arguments)?;
    let protocol = resolve_target_node(first, outer, chain, env, src)?;
    let mut target_names = Vec::new();
    if let Some(keywords) = named_child_kind(arguments, "keywords")
        && let Some(for_value) = keywords_pair_value(keywords, "for", src)
    {
        if for_value.kind() == "list" {
            let mut cursor = for_value.walk();
            for child in for_value.named_children(&mut cursor) {
                if child.kind() == "comment" {
                    continue;
                }
                if let Some(target) = resolve_target_node(child, outer, chain, env, src) {
                    target_names.push(target);
                }
            }
        } else if let Some(target) = resolve_target_node(for_value, outer, chain, env, src) {
            target_names.push(target);
        }
    } else if let Some(parent) = outer {
        target_names.push(parent.to_owned());
    }
    if target_names.is_empty() {
        return None;
    }
    Some(
        target_names
            .into_iter()
            .map(|target| format!("{protocol}::{target}"))
            .collect(),
    )
}

fn is_skipped_directive_alias(node: Node<'_>, src: &[u8]) -> bool {
    let mut cursor = node.parent();
    while let Some(parent) = cursor {
        if parent.kind() == "call"
            && let Some(target) = call_target_text(parent, src)
            && let Some(arguments) = call_arguments(parent)
        {
            if DIRECTIVE_TARGETS.contains(&target) {
                if let Some(first) = first_named_child(arguments)
                    && node_within(node, first)
                {
                    return true;
                }
                if matches!(target, "alias" | "require")
                    && let Some(keywords) = named_child_kind(arguments, "keywords")
                    && let Some(as_value) = keywords_pair_value(keywords, "as", src)
                    && node_within(node, as_value)
                {
                    return true;
                }
            } else if matches!(target, "defmodule" | "defprotocol")
                && let Some(first) = first_named_child(arguments)
                && node_within(node, first)
            {
                return true;
            }
        }
        cursor = parent.parent();
    }
    false
}

fn node_within(node: Node<'_>, container: Node<'_>) -> bool {
    node.start_byte() >= container.start_byte() && node.end_byte() <= container.end_byte()
}

fn module_dot_parent<'a>(node: Node<'a>, src: &[u8]) -> Option<Node<'a>> {
    let parent = node.parent()?;
    if parent.kind() != "dot" || parent.child_by_field_name("right") != Some(node) {
        return None;
    }
    let left = parent.child_by_field_name("left")?;
    is_absolute_name_expr(left, src).then_some(parent)
}

fn inside_function_body(node: Node<'_>, src: &[u8]) -> bool {
    let mut cursor = node.parent();
    while let Some(parent) = cursor {
        if parent.kind() == "call"
            && call_target_text(parent, src)
                .is_some_and(|target| FUNCTION_TARGETS.contains(&target))
        {
            return true;
        }
        cursor = parent.parent();
    }
    false
}

fn push_test_call(
    out: &mut SpanBuilder<'_>,
    call: Node<'_>,
    src: &[u8],
    file_module: &str,
    env: &AliasScopes,
) {
    let Some(title_node) = call_arguments(call).and_then(first_named_child) else {
        return;
    };
    if title_node.kind() != "string" || contains_interpolation(title_node) {
        return;
    }
    let Ok(raw_title) = title_node.utf8_text(src) else {
        return;
    };
    let leaf = slugify_test_name(strip_quotes(raw_title));
    if leaf.is_empty() {
        return;
    }
    let mut suites = Vec::new();
    let mut cursor = call.parent();
    while let Some(ancestor) = cursor {
        if ancestor.kind() == "call"
            && call_target_text(ancestor, src) == Some("describe")
            && let Some(arguments) = call_arguments(ancestor)
            && let Some(first) = first_named_child(arguments)
            && first.kind() == "string"
            && !contains_interpolation(first)
            && let Ok(title) = first.utf8_text(src)
        {
            let slug = slugify_test_name(strip_quotes(title));
            if !slug.is_empty() {
                suites.push(slug);
            }
        }
        cursor = ancestor.parent();
    }
    suites.reverse();
    let qualified = if suites.is_empty() {
        leaf.clone()
    } else {
        format!("{}::{leaf}", suites.join("::"))
    };
    let module = env
        .current_modules(call, src)
        .into_iter()
        .next()
        .unwrap_or_else(|| file_module.to_owned());
    out.push_decl(
        DeclSpec::new(call, DeclKind::Function, &leaf)
            .module_path(module)
            .qualified(qualified)
            .test(true),
    );
}

fn contains_interpolation(node: Node<'_>) -> bool {
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        if current.kind() == "interpolation" {
            return true;
        }
        let mut cursor = current.walk();
        let children: Vec<Node<'_>> = current.named_children(&mut cursor).collect();
        stack.extend(children);
    }
    false
}

fn slugify_test_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_us = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_us = false;
        } else if !prev_us && !out.is_empty() {
            out.push('_');
            prev_us = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

fn merge_function_clauses(spans: &mut Vec<SymbolSpan>, clauses: &[FunctionClause]) {
    let mut groups: BTreeMap<(String, String, bool, usize), Vec<usize>> = BTreeMap::new();
    for clause in clauses {
        if clause.index >= spans.len() {
            continue;
        }
        groups
            .entry((
                clause.module_path.clone(),
                clause.qualified.clone(),
                clause.is_public,
                clause.arity,
            ))
            .or_default()
            .push(clause.index);
    }
    let is_declaration_gap = |spans: &[SymbolSpan], start: usize, end: usize, skip: &[usize]| {
        spans.iter().enumerate().any(|(index, span)| {
            !skip.contains(&index)
                && span.as_decl().is_some()
                && span.start_line() > start
                && span.start_line() < end
        })
    };
    let mut replacements: BTreeMap<usize, SymbolSpan> = BTreeMap::new();
    let mut removed: BTreeSet<usize> = BTreeSet::new();
    for (_, mut members) in groups {
        if members.len() < 2 {
            continue;
        }
        members.sort_by_key(|&index| (spans[index].start_line(), index));
        members.dedup();
        if members.len() < 2 {
            continue;
        }
        let adjacent = members.windows(2).all(|pair| {
            let left = &spans[pair[0]];
            let right = &spans[pair[1]];
            !is_declaration_gap(spans, left.end_line(), right.start_line(), &members)
        });
        if !adjacent {
            continue;
        }
        let first_index = members[0];
        let member_spans: Vec<SymbolSpan> =
            members.iter().map(|&index| spans[index].clone()).collect();
        let mut merged = member_spans[0].clone();
        let start = member_spans
            .iter()
            .map(SymbolSpan::start_line)
            .min()
            .unwrap_or(1);
        let end = member_spans
            .iter()
            .map(SymbolSpan::end_line)
            .max()
            .unwrap_or(start);
        merged.span = LineSpan::new(start, end);
        if let SymbolDetails::Decl(decl) = &mut merged.details {
            let signatures = member_spans
                .iter()
                .filter_map(|span| span.signature().map(str::to_owned))
                .fold(Vec::new(), |mut acc, signature| {
                    if !acc.contains(&signature) {
                        acc.push(signature);
                    }
                    acc
                });
            decl.signature = (!signatures.is_empty()).then(|| signatures.join(" | "));
            let mut hasher = blake3::Hasher::new();
            for member in &member_spans {
                hasher.update(member.body_hash().unwrap_or_default().as_bytes());
            }
            decl.body_hash = Some(hasher.finalize().to_hex().to_string());
            decl.is_public = member_spans.iter().any(SymbolSpan::is_public);
        }
        replacements.insert(first_index, merged);
        for index in members.into_iter().skip(1) {
            removed.insert(index);
        }
    }
    if replacements.is_empty() {
        return;
    }
    for (index, span) in replacements {
        spans[index] = span;
    }
    let mut index = 0usize;
    spans.retain(|_| {
        let keep = !removed.contains(&index);
        index += 1;
        keep
    });
}
