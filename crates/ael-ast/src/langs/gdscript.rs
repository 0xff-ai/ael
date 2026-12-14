//! GDScript (`*.gd`) Tree-sitter query adapter and resource dependency resolver.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

use crate::index::ImportResolveCtx;
use crate::langs::LanguageSpec;
use crate::model::{DeclKind, ImportRef, LanguageId, ResolvedImportTarget, SymbolSpan};
use crate::query::{
    DeclSpec, SpanBuilder, compile_query, node_header_before_trim, path_is_test_or_bench,
    path_module_parts, strip_quotes,
};

const SYMBOLS_SCM: &str = include_str!("../../queries/gdscript/symbols.scm");
static QUERY: OnceLock<Query> = OnceLock::new();

/// Tree-sitter language adapter for GDScript (`*.gd`).
#[derive(Debug, Default, Clone, Copy)]
pub struct GdScriptLang;

impl GdScriptLang {
    fn query(&self) -> &'static Query {
        QUERY.get_or_init(|| compile_query(&tree_sitter_gdscript::LANGUAGE.into(), SYMBOLS_SCM))
    }
}

impl LanguageSpec for GdScriptLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::GdScript
    }

    fn ts_language(&self, _path: &Path) -> Language {
        tree_sitter_gdscript::LANGUAGE.into()
    }

    fn comment_node_kinds(&self) -> &'static [&'static str] {
        &["comment"]
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        let file_module = path_module_parts(path, &["gd"]).join("::");
        let mut out = SpanBuilder::new(path, file_module.clone(), source);
        let src = source.as_bytes();
        let script_class = script_class_name(tree.root_node(), src);
        let path_is_test = path_is_test_or_bench(path);

        let query = self.query();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), src);
        while let Some(m) = matches.next() {
            let mut item_node: Option<(&str, Node<'_>)> = None;
            let mut name_node: Option<Node<'_>> = None;
            let mut callee_node: Option<Node<'_>> = None;
            let mut resource_node: Option<Node<'_>> = None;
            let mut extends_node: Option<Node<'_>> = None;
            for cap in m.captures() {
                let cap_name = query.capture_names()[cap.index as usize];
                match cap_name {
                    "name" => name_node = Some(cap.node),
                    "callee" => callee_node = Some(cap.node),
                    "resource_path" => resource_node = Some(cap.node),
                    "extends_path" => extends_node = Some(cap.node),
                    other => item_node = Some((other, cap.node)),
                }
            }
            let Some((tag, node)) = item_node else {
                continue;
            };

            match tag {
                "extends" => {
                    if let Some(resource) = extends_node
                        .and_then(|path| path.utf8_text(src).ok())
                        .map(strip_quotes)
                    {
                        push_resource_import(&mut out, node, resource);
                    }
                }
                "resource_call" => {
                    let Some(callee) = callee_node.and_then(|callee| callee.utf8_text(src).ok())
                    else {
                        continue;
                    };
                    if callee != "preload" && callee != "load" {
                        continue;
                    }
                    if let Some(resource) = resource_node
                        .and_then(|path| path.utf8_text(src).ok())
                        .map(strip_quotes)
                    {
                        push_resource_import(&mut out, node, resource);
                    }
                }
                "class_name" => {
                    let Some(name) = name_node.and_then(|name| name.utf8_text(src).ok()) else {
                        continue;
                    };
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::Class, name)
                            .qualified(name.to_string())
                            .module_path(file_module.clone())
                            .public(is_public_name(name))
                            .signature(node_header_before_trim(node, src, None, &['\n'])),
                    );
                }
                "class" | "enum" => {
                    let Some(name) = name_node.and_then(|name| name.utf8_text(src).ok()) else {
                        continue;
                    };
                    let prefix = declaration_prefix(node, script_class.as_deref(), src);
                    let qualified = qualified_name(&prefix, name);
                    let kind = if tag == "class" {
                        DeclKind::Class
                    } else {
                        DeclKind::Enum
                    };
                    out.push_decl(
                        DeclSpec::new(node, kind, name)
                            .qualified(qualified)
                            .module_path(file_module.clone())
                            .public(is_public_name(name))
                            .signature(node_header_before_trim(
                                node,
                                src,
                                node.child_by_field_name("body"),
                                &[':'],
                            )),
                    );
                }
                "function" => {
                    let Some(name) = name_node.and_then(|name| name.utf8_text(src).ok()) else {
                        continue;
                    };
                    let prefix = declaration_prefix(node, script_class.as_deref(), src);
                    let qualified = qualified_name(&prefix, name);
                    let in_class = has_class_ancestor(node) || script_class.is_some();
                    let kind = if in_class {
                        DeclKind::Method
                    } else {
                        DeclKind::Function
                    };
                    let is_test = path_is_test || name.starts_with("test_");
                    out.push_decl(
                        DeclSpec::new(node, kind, name)
                            .qualified(qualified)
                            .module_path(file_module.clone())
                            .public(is_public_name(name))
                            .test(is_test)
                            .signature(node_header_before_trim(
                                node,
                                src,
                                node.child_by_field_name("body"),
                                &[':'],
                            )),
                    );
                }
                "const" | "signal" | "static_var" => {
                    let Some(name) = name_node.and_then(|name| name.utf8_text(src).ok()) else {
                        continue;
                    };
                    let prefix = declaration_prefix(node, script_class.as_deref(), src);
                    let qualified = qualified_name(&prefix, name);
                    let kind = if tag == "static_var" {
                        DeclKind::Static
                    } else {
                        DeclKind::Const
                    };
                    out.push_decl(
                        DeclSpec::new(node, kind, name)
                            .qualified(qualified)
                            .module_path(file_module.clone())
                            .public(is_public_name(name))
                            .signature(node_header_before_trim(node, src, None, &['\n'])),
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
        let ImportRef::GdScriptResource(resource) = import else {
            return Vec::new();
        };
        resolve_resource(ctx, resource)
            .into_iter()
            .map(|file| ResolvedImportTarget {
                file,
                via_reexport: None,
            })
            .collect()
    }
}

fn push_resource_import(out: &mut SpanBuilder<'_>, node: Node<'_>, resource: &str) {
    if resource.is_empty() || resource.starts_with("uid://") {
        return;
    }
    out.push_import(
        node,
        resource.to_string(),
        ImportRef::GdScriptResource(resource.to_string()),
    );
}

fn resolve_resource(ctx: &ImportResolveCtx<'_>, resource: &str) -> Vec<String> {
    let candidates = if let Some(project_path) = resource.strip_prefix("res://") {
        let project_path = project_path.trim_start_matches('/');
        ctx.index
            .parsed_files()
            .filter(|file| *file == project_path || file.ends_with(&format!("/{project_path}")))
            .map(str::to_string)
            .collect::<BTreeSet<_>>()
    } else if resource.starts_with("./") || resource.starts_with("../") {
        let base = ctx.from_file.rsplit_once('/').map_or("", |(dir, _)| dir);
        let normalized = normalize_relative_path(base, resource);
        if ctx.index.contains_file(&normalized) {
            BTreeSet::from([normalized])
        } else {
            BTreeSet::new()
        }
    } else if ctx.index.contains_file(resource) {
        BTreeSet::from([resource.to_string()])
    } else {
        BTreeSet::new()
    };
    candidates.into_iter().collect()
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

fn script_class_name(root: Node<'_>, src: &[u8]) -> Option<String> {
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        if child.kind() != "class_name_statement" {
            continue;
        }
        return child
            .child_by_field_name("name")
            .and_then(|name| name.utf8_text(src).ok())
            .map(str::to_string);
    }
    None
}

fn declaration_prefix(node: Node<'_>, script_class: Option<&str>, src: &[u8]) -> Vec<String> {
    let mut classes = enclosing_class_names(node, src);
    if let Some(script_class) = script_class
        && classes.first().is_none_or(|first| first != script_class)
    {
        classes.insert(0, script_class.to_string());
    }
    classes
}

fn enclosing_class_names(node: Node<'_>, src: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let mut current = node.parent();
    while let Some(parent) = current {
        if parent.kind() == "class_definition"
            && let Some(name) = parent
                .child_by_field_name("name")
                .and_then(|name| name.utf8_text(src).ok())
        {
            names.push(name.to_string());
        }
        current = parent.parent();
    }
    names.reverse();
    names
}

fn has_class_ancestor(mut node: Node<'_>) -> bool {
    while let Some(parent) = node.parent() {
        if parent.kind() == "class_definition" {
            return true;
        }
        node = parent;
    }
    false
}

fn qualified_name(prefix: &[String], name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{}::{name}", prefix.join("::"))
    }
}

fn is_public_name(name: &str) -> bool {
    !name.starts_with('_')
}
