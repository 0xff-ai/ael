//! Luau (`*.luau`, `*.lua`) Tree-sitter query adapter and module resolver.

use std::path::Path;
use std::sync::OnceLock;

use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

use crate::index::ImportResolveCtx;
use crate::langs::LanguageSpec;
use crate::model::{DeclKind, ImportRef, LanguageId, ResolvedImportTarget, SymbolSpan};
use crate::query::{
    DeclSpec, SpanBuilder, compile_query, find_first_descendant_text, node_header_before_trim,
    path_is_test_or_bench, path_module_parts, strip_quotes,
};

const SYMBOLS_SCM: &str = include_str!("../../queries/luau/symbols.scm");
static QUERY: OnceLock<Query> = OnceLock::new();

/// Tree-sitter language adapter for Luau (`*.luau`, `*.lua`).
#[derive(Debug, Default, Clone, Copy)]
pub struct LuauLang;

impl LuauLang {
    fn query(&self) -> &'static Query {
        QUERY.get_or_init(|| compile_query(&tree_sitter_luau::LANGUAGE.into(), SYMBOLS_SCM))
    }
}

impl LanguageSpec for LuauLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::Luau
    }

    fn ts_language(&self, _path: &Path) -> Language {
        tree_sitter_luau::LANGUAGE.into()
    }

    fn comment_node_kinds(&self) -> &'static [&'static str] {
        &["comment"]
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        let file_module = path_module_parts(path, &["luau", "lua"]).join("::");
        let mut out = SpanBuilder::new(path, file_module.clone(), source);
        let src = source.as_bytes();
        let path_is_test = path_is_test_or_bench(path);

        let query = self.query();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), src);
        while let Some(m) = matches.next() {
            let mut item_node: Option<(&str, Node<'_>)> = None;
            let mut name_node: Option<Node<'_>> = None;
            let mut callee_node: Option<Node<'_>> = None;
            let mut require_node: Option<Node<'_>> = None;
            for cap in m.captures() {
                let cap_name = query.capture_names()[cap.index as usize];
                match cap_name {
                    "name" => name_node = Some(cap.node),
                    "callee" => callee_node = Some(cap.node),
                    "require_path" => require_node = Some(cap.node),
                    other => item_node = Some((other, cap.node)),
                }
            }
            let Some((tag, node)) = item_node else {
                continue;
            };

            match tag {
                "function" => {
                    let Some(name_node) = name_node else {
                        continue;
                    };
                    let Some((parts, leaf, is_method)) = function_name_parts(name_node, src) else {
                        continue;
                    };
                    let local = node_text(node, src)
                        .is_some_and(|text| text.trim_start().starts_with("local function"));
                    let kind = if is_method {
                        DeclKind::Method
                    } else {
                        DeclKind::Function
                    };
                    let qualified = parts.join("::");
                    let is_test = path_is_test || leaf.starts_with("test_");
                    out.push_decl(
                        DeclSpec::new(node, kind, leaf)
                            .qualified(qualified)
                            .module_path(file_module.clone())
                            .public(!local && is_public_name(leaf))
                            .test(is_test)
                            .signature(node_header_before_trim(
                                node,
                                src,
                                node.child_by_field_name("body"),
                                &['\n'],
                            )),
                    );
                }
                "type_alias" => {
                    let Some(name_node) = name_node else {
                        continue;
                    };
                    let Some(name) = type_alias_name(name_node, src) else {
                        continue;
                    };
                    let public = node_text(node, src)
                        .is_some_and(|text| text.trim_start().starts_with("export type"));
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::TypeAlias, &name)
                            .qualified(name.clone())
                            .module_path(file_module.clone())
                            .public(public && is_public_name(&name))
                            .signature(type_signature(node, src)),
                    );
                }
                "local_value" => extract_local_values(node, &file_module, src, &mut out),
                "require_call" => {
                    let Some(callee) = callee_node.and_then(|callee| callee.utf8_text(src).ok())
                    else {
                        continue;
                    };
                    if callee != "require" {
                        continue;
                    }
                    let Some(raw) = require_node.and_then(|path| path.utf8_text(src).ok()) else {
                        continue;
                    };
                    let module = strip_quotes(raw);
                    if module.is_empty() {
                        continue;
                    }
                    out.push_import(
                        node,
                        module.to_string(),
                        ImportRef::LuauModule(module.to_string()),
                    );
                }
                _ => {}
            }
        }

        out.finish()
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
        let ImportRef::LuauModule(module) = import else {
            return Vec::new();
        };
        resolve_module(ctx, module)
            .into_iter()
            .map(|file| ResolvedImportTarget {
                file,
                via_reexport: None,
            })
            .collect()
    }
}

fn extract_local_values(node: Node<'_>, file_module: &str, src: &[u8], out: &mut SpanBuilder<'_>) {
    if node.parent().is_none_or(|parent| parent.kind() != "chunk") {
        return;
    }
    for list in descendants(node, "variable_list") {
        let is_const = list
            .utf8_text(src)
            .ok()
            .is_some_and(|text| text.contains("<const>"));
        let kind = if is_const {
            DeclKind::Const
        } else {
            DeclKind::Static
        };
        let mut cursor = list.walk();
        for name_node in list.children_by_field_name("name", &mut cursor) {
            let Ok(name) = name_node.utf8_text(src) else {
                continue;
            };
            out.push_decl(
                DeclSpec::new(node, kind, name)
                    .qualified(name.to_string())
                    .module_path(file_module.to_string())
                    .public(false)
                    .signature(node_header_before_trim(node, src, None, &['\n'])),
            );
        }
    }
}

fn resolve_module(ctx: &ImportResolveCtx<'_>, module: &str) -> Vec<String> {
    if !module.starts_with("./") && !module.starts_with("../") {
        return Vec::new();
    }
    let base = ctx.from_file.rsplit_once('/').map_or("", |(dir, _)| dir);
    let normalized = normalize_relative_path(base, module);
    let candidates = [
        normalized.clone(),
        format!("{normalized}.luau"),
        format!("{normalized}.lua"),
        format!("{normalized}/init.luau"),
        format!("{normalized}/init.lua"),
    ];
    candidates
        .into_iter()
        .find(|candidate| ctx.index.contains_file(candidate))
        .into_iter()
        .collect()
}

fn normalize_relative_path(base: &str, path: &str) -> String {
    let mut parts: Vec<&str> = if base.is_empty() {
        Vec::new()
    } else {
        base.split('/').collect()
    };
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

fn function_name_parts<'a>(node: Node<'_>, src: &'a [u8]) -> Option<(Vec<String>, &'a str, bool)> {
    match node.kind() {
        "identifier" => {
            let name = node.utf8_text(src).ok()?;
            Some((vec![name.to_string()], name, false))
        }
        "dot_index_expression" => {
            let mut parts = table_parts(node.child_by_field_name("table")?, src)?;
            let leaf = node.child_by_field_name("field")?.utf8_text(src).ok()?;
            parts.push(leaf.to_string());
            Some((parts, leaf, false))
        }
        "method_index_expression" => {
            let mut parts = table_parts(node.child_by_field_name("table")?, src)?;
            let leaf = node.child_by_field_name("method")?.utf8_text(src).ok()?;
            parts.push(leaf.to_string());
            Some((parts, leaf, true))
        }
        _ => None,
    }
}

fn table_parts(node: Node<'_>, src: &[u8]) -> Option<Vec<String>> {
    match node.kind() {
        "identifier" => Some(vec![node.utf8_text(src).ok()?.to_string()]),
        "dot_index_expression" => {
            let mut parts = table_parts(node.child_by_field_name("table")?, src)?;
            parts.push(
                node.child_by_field_name("field")?
                    .utf8_text(src)
                    .ok()?
                    .to_string(),
            );
            Some(parts)
        }
        _ => None,
    }
}

fn type_alias_name(node: Node<'_>, src: &[u8]) -> Option<String> {
    if node.kind() == "identifier" {
        return node.utf8_text(src).ok().map(str::to_string);
    }
    find_first_descendant_text(node, "identifier", src).map(str::to_string)
}

fn type_signature(node: Node<'_>, src: &[u8]) -> Option<String> {
    let text = node.utf8_text(src).ok()?;
    let header = text.split_once('=').map_or(text, |(left, _)| left).trim();
    Some(header.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn node_text<'a>(node: Node<'_>, src: &'a [u8]) -> Option<&'a str> {
    node.utf8_text(src).ok()
}

fn descendants<'a>(node: Node<'a>, kind: &str) -> Vec<Node<'a>> {
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        if current.id() != node.id() && current.kind() == kind {
            out.push(current);
        }
        let mut cursor = current.walk();
        let children: Vec<_> = current.named_children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    out
}

fn is_public_name(name: &str) -> bool {
    !name.starts_with('_')
}
