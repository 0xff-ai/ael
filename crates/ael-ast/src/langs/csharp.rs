//! C# (`*.cs`) Tree-sitter query adapter and namespace import resolver.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

use crate::index::ImportResolveCtx;
use crate::langs::LanguageSpec;
use crate::model::{DeclKind, ImportRef, LanguageId, ResolvedImportTarget, SymbolKind, SymbolSpan};
use crate::query::{
    DeclSpec, SpanBuilder, brace_or_semi_signature, compile_query, path_is_test_or_bench,
    path_module_parts,
};

const SYMBOLS_SCM: &str = include_str!("../../queries/csharp/symbols.scm");
static QUERY: OnceLock<Query> = OnceLock::new();

/// Tree-sitter language adapter for C# (`*.cs`).
#[derive(Debug, Default, Clone, Copy)]
pub struct CSharpLang;

impl CSharpLang {
    fn query(&self) -> &'static Query {
        QUERY.get_or_init(|| compile_query(&tree_sitter_c_sharp::LANGUAGE.into(), SYMBOLS_SCM))
    }
}

impl LanguageSpec for CSharpLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::CSharp
    }

    fn ts_language(&self, _path: &Path) -> Language {
        tree_sitter_c_sharp::LANGUAGE.into()
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        let file_module = path_module_parts(path, &["cs"]).join("::");
        let mut out = SpanBuilder::new(path, file_module.clone(), source);
        let src = source.as_bytes();
        let file_namespace = file_scoped_namespace(tree.root_node(), src);
        let path_is_test = path_is_test_or_bench(path);

        let query = self.query();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), src);
        while let Some(m) = matches.next() {
            let mut item_node: Option<(&str, Node<'_>)> = None;
            let mut name_node: Option<Node<'_>> = None;
            for cap in m.captures() {
                let cap_name = query.capture_names()[cap.index as usize];
                match cap_name {
                    "name" => name_node = Some(cap.node),
                    other => item_node = Some((other, cap.node)),
                }
            }
            let Some((tag, node)) = item_node else {
                continue;
            };

            match tag {
                "using" => {
                    if let Some(namespace) = parse_using_directive(node, src) {
                        out.push_import(
                            node,
                            namespace.clone(),
                            ImportRef::CSharpNamespace(namespace),
                        );
                    }
                }
                "namespace" | "file_namespace" => {
                    let Some(raw_name) = name_node.and_then(|name| name.utf8_text(src).ok()) else {
                        continue;
                    };
                    let qualified = if tag == "file_namespace" {
                        normalize_namespace(raw_name)
                    } else {
                        let mut parts = namespace_context(node, file_namespace.as_deref(), src);
                        parts.extend(namespace_parts(raw_name));
                        parts.join("::")
                    };
                    if qualified.is_empty() {
                        continue;
                    }
                    let name = qualified
                        .rsplit("::")
                        .next()
                        .unwrap_or(&qualified)
                        .to_string();
                    let module_path = namespace_context(node, None, src).join("::");
                    out.push_module(node, module_path, &name, qualified, true);
                }
                "class" | "struct" | "interface" | "enum" | "record" | "delegate" => {
                    let Some(name) = name_node.and_then(|name| name.utf8_text(src).ok()) else {
                        continue;
                    };
                    let namespace = namespace_context(node, file_namespace.as_deref(), src);
                    let types = enclosing_type_names(node, src);
                    let kind = match tag {
                        "class" => DeclKind::Class,
                        "struct" => DeclKind::Struct,
                        "interface" => DeclKind::Interface,
                        "enum" => DeclKind::Enum,
                        "record" if record_is_struct(node, src) => DeclKind::Struct,
                        "record" => DeclKind::Class,
                        "delegate" => DeclKind::TypeAlias,
                        _ => unreachable!(),
                    };
                    let qualified = qualified_name(&namespace, &types, name);
                    let module_path = module_path(&namespace, &file_module);
                    let signature =
                        brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                    out.push_decl(
                        DeclSpec::new(node, kind, name)
                            .qualified(qualified)
                            .module_path(module_path)
                            .public(effectively_public(node, src))
                            .signature(signature),
                    );
                }
                "method" => {
                    let Some(name) = name_node.and_then(|name| name.utf8_text(src).ok()) else {
                        continue;
                    };
                    let namespace = namespace_context(node, file_namespace.as_deref(), src);
                    let types = enclosing_type_names(node, src);
                    if types.is_empty() {
                        continue;
                    }
                    let qualified = qualified_name(&namespace, &types, name);
                    let module_path = module_path(&namespace, &file_module);
                    let signature =
                        brace_or_semi_signature(node, src, node.child_by_field_name("body"));
                    let is_test =
                        has_test_attribute(node, src) || (path_is_test && name.starts_with("Test"));
                    out.push_decl(
                        DeclSpec::new(node, DeclKind::Method, name)
                            .qualified(qualified)
                            .module_path(module_path)
                            .public(method_is_public(node, src))
                            .test(is_test)
                            .signature(signature),
                    );
                }
                "field" => {
                    extract_field_symbols(
                        node,
                        path,
                        &file_module,
                        file_namespace.as_deref(),
                        src,
                        &mut out,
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
        let ImportRef::CSharpNamespace(namespace) = import else {
            return Vec::new();
        };
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for span in ctx.index.resolve(namespace) {
            if !matches!(span.kind(), SymbolKind::Module) && !span.kind().is_type() {
                continue;
            }
            if seen.insert(span.file.as_str().to_string()) {
                out.push(ResolvedImportTarget {
                    file: span.file.as_str().to_string(),
                    via_reexport: None,
                });
            }
        }
        out
    }
}

fn extract_field_symbols(
    node: Node<'_>,
    path: &Path,
    file_module: &str,
    file_namespace: Option<&str>,
    src: &[u8],
    out: &mut SpanBuilder<'_>,
) {
    let modifiers = modifiers(node, src);
    let is_const = modifiers.contains(&"const");
    let is_static = modifiers.contains(&"static");
    if !is_const && !is_static {
        return;
    }
    let kind = if is_const {
        DeclKind::Const
    } else {
        DeclKind::Static
    };
    let namespace = namespace_context(node, file_namespace, src);
    let types = enclosing_type_names(node, src);
    if types.is_empty() {
        return;
    }
    let module_path = module_path(&namespace, file_module);
    let signature = brace_or_semi_signature(node, src, None);
    for declarator in descendants(node, "variable_declarator") {
        let Some(name_node) = declarator.child_by_field_name("name") else {
            continue;
        };
        let Ok(name) = name_node.utf8_text(src) else {
            continue;
        };
        let qualified = qualified_name(&namespace, &types, name);
        out.push_decl(
            DeclSpec::new(node, kind, name)
                .qualified(qualified)
                .module_path(module_path.clone())
                .public(effectively_public(node, src))
                .signature(signature.clone()),
        );
    }
    let _ = path;
}

fn file_scoped_namespace(root: Node<'_>, src: &[u8]) -> Option<String> {
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        if child.kind() != "file_scoped_namespace_declaration" {
            continue;
        }
        let name = child
            .child_by_field_name("name")
            .and_then(|name| name.utf8_text(src).ok())?;
        return Some(normalize_namespace(name));
    }
    None
}

fn namespace_parts(raw: &str) -> Vec<String> {
    normalize_namespace(raw)
        .split("::")
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

fn normalize_namespace(raw: &str) -> String {
    raw.trim()
        .trim_end_matches(';')
        .trim_start_matches("global::")
        .split('.')
        .filter(|part| !part.trim().is_empty())
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("::")
}

fn namespace_context(node: Node<'_>, file_namespace: Option<&str>, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(namespace) = file_namespace {
        out.extend(
            namespace
                .split("::")
                .filter(|part| !part.is_empty())
                .map(str::to_string),
        );
    }
    let mut nested = Vec::new();
    let mut current = node.parent();
    while let Some(parent) = current {
        if parent.kind() == "namespace_declaration"
            && let Some(name) = parent
                .child_by_field_name("name")
                .and_then(|name| name.utf8_text(src).ok())
        {
            nested.push(namespace_parts(name));
        }
        current = parent.parent();
    }
    for parts in nested.into_iter().rev() {
        out.extend(parts);
    }
    out
}

fn enclosing_type_names(node: Node<'_>, src: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    let mut current = node.parent();
    while let Some(parent) = current {
        if is_type_declaration(parent.kind())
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

fn is_type_declaration(kind: &str) -> bool {
    matches!(
        kind,
        "class_declaration"
            | "struct_declaration"
            | "interface_declaration"
            | "enum_declaration"
            | "record_declaration"
    )
}

fn qualified_name(namespace: &[String], types: &[String], name: &str) -> String {
    let mut parts = Vec::new();
    parts.extend(namespace.iter().cloned());
    parts.extend(types.iter().cloned());
    parts.push(name.to_string());
    parts.join("::")
}

fn module_path(namespace: &[String], file_module: &str) -> String {
    if namespace.is_empty() {
        file_module.to_string()
    } else {
        namespace.join("::")
    }
}

fn modifiers<'a>(node: Node<'a>, src: &'a [u8]) -> Vec<&'a str> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .filter(|child| child.kind() == "modifier")
        .filter_map(|child| child.utf8_text(src).ok())
        .collect()
}

fn effectively_public(node: Node<'_>, src: &[u8]) -> bool {
    if !modifiers(node, src).contains(&"public") {
        return false;
    }
    let mut current = node.parent();
    while let Some(parent) = current {
        if is_type_declaration(parent.kind()) && !modifiers(parent, src).contains(&"public") {
            return false;
        }
        current = parent.parent();
    }
    true
}

fn method_is_public(node: Node<'_>, src: &[u8]) -> bool {
    if effectively_public(node, src) {
        return true;
    }
    let Some(parent) = node.parent() else {
        return false;
    };
    let in_interface = parent.kind() == "declaration_list"
        && parent
            .parent()
            .is_some_and(|owner| owner.kind() == "interface_declaration");
    if !in_interface {
        return false;
    }
    let modifiers = modifiers(node, src);
    !modifiers
        .iter()
        .any(|modifier| matches!(*modifier, "private" | "protected" | "internal"))
}

fn record_is_struct(node: Node<'_>, src: &[u8]) -> bool {
    node.utf8_text(src)
        .ok()
        .and_then(|text| text.split('{').next())
        .is_some_and(|header| header.split_whitespace().any(|word| word == "struct"))
}

fn has_test_attribute(node: Node<'_>, src: &[u8]) -> bool {
    descendants(node, "attribute").iter().any(|attribute| {
        let Some(name) = attribute
            .child_by_field_name("name")
            .and_then(|name| name.utf8_text(src).ok())
        else {
            return false;
        };
        let leaf = name.rsplit('.').next().unwrap_or(name);
        let leaf = leaf.strip_suffix("Attribute").unwrap_or(leaf);
        matches!(leaf, "Fact" | "Theory" | "Test" | "TestMethod" | "TestCase")
    })
}

fn descendants<'a>(node: Node<'a>, kind: &str) -> Vec<Node<'a>> {
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(current) = stack.pop() {
        if current != node && current.kind() == kind {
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

fn parse_using_directive(node: Node<'_>, src: &[u8]) -> Option<String> {
    let raw = node
        .utf8_text(src)
        .ok()?
        .trim()
        .trim_end_matches(';')
        .trim();
    let mut text = raw.strip_prefix("global").unwrap_or(raw).trim();
    text = text.strip_prefix("using")?.trim();
    if let Some((_, rhs)) = text.split_once('=') {
        text = rhs.trim();
    }
    text = text.strip_prefix("static").unwrap_or(text).trim();
    text = text.trim_start_matches("global::").trim();
    if text.is_empty() || text.contains('<') {
        return None;
    }
    let namespace = normalize_namespace(text);
    (!namespace.is_empty()).then_some(namespace)
}
