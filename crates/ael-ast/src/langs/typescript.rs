//! TypeScript and JavaScript Tree-sitter query adapter and import resolver.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::iter::Peekable;
use std::path::Path;
use std::str::Chars;
use std::sync::OnceLock;

use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

use crate::index::{ImportResolveCtx, SymbolIndex};
use crate::langs::LanguageSpec;
use crate::model::{
    DeclKind, ExternalImport, ImportDestination, ImportRef, ImportResolution, LabelSpan,
    LanguageId, RepoPath, ResolvedImportTarget, SymbolSpan, TypeScriptBindings, TypeScriptExport,
    TypeScriptExports,
};
use crate::paths::{dir_of, normalize_rel_path, normalize_repo_path};
use crate::query::{
    DeclSpec, SpanBuilder, compile_query, has_child_text, node_header_before, parse_tree,
    path_is_test_or_bench, path_module_parts, strip_quotes,
};

const SYMBOLS_SCM: &str = include_str!("../../queries/typescript/symbols.scm");
static TS_QUERY: OnceLock<Query> = OnceLock::new();
static TSX_QUERY: OnceLock<Query> = OnceLock::new();

/// Tree-sitter language adapter for TypeScript and JavaScript.
#[derive(Debug, Default, Clone, Copy)]
pub struct TypeScriptLang;

impl TypeScriptLang {
    pub(crate) fn extract_indexed(
        file: &str,
        source: &str,
        include_labels: bool,
    ) -> (Vec<SymbolSpan>, Vec<LabelSpan>, TypeScriptModule) {
        let path = Path::new(file);
        super::extract_indexed(&Self, path, source, include_labels, |tree| {
            (
                Self.extract_symbols_from_tree(path, source, tree),
                TypeScriptModule::extract(tree.root_node(), file, source.as_bytes()),
            )
        })
    }

    fn query_for(&self, path: &Path) -> &'static Query {
        if is_tsx(path) {
            TSX_QUERY.get_or_init(|| {
                compile_query(&tree_sitter_typescript::LANGUAGE_TSX.into(), SYMBOLS_SCM)
            })
        } else {
            TS_QUERY.get_or_init(|| {
                compile_query(
                    &tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                    SYMBOLS_SCM,
                )
            })
        }
    }
}

impl LanguageSpec for TypeScriptLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::TypeScript
    }

    fn ts_language(&self, path: &Path) -> Language {
        if is_tsx(path) {
            tree_sitter_typescript::LANGUAGE_TSX.into()
        } else {
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
        }
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        let mut out = SpanBuilder::new(path, ts_module(path), source);

        let mut functions = BTreeSet::new();
        let path_is_test = ts_path_is_test(path);
        let query = self.query_for(path);
        let src = source.as_bytes();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), src);
        let mut require_scopes = RequireScopes::default();

        while let Some(m) = matches.next() {
            let mut item_node: Option<(&str, Node<'_>)> = None;
            let mut name_node: Option<Node<'_>> = None;
            let mut source_node: Option<Node<'_>> = None;
            let mut call_fn_node: Option<Node<'_>> = None;
            let mut test_name_node: Option<Node<'_>> = None;
            let mut is_require = false;

            for cap in m.captures() {
                let cap_name = query.capture_names()[cap.index as usize];
                match cap_name {
                    "name" => name_node = Some(cap.node),
                    "source" => source_node = Some(cap.node),
                    "first_arg" => {
                        source_node = cap
                            .node
                            .parent()
                            .and_then(first_ts_child)
                            .filter(|first| *first == cap.node);
                    }
                    "call_fn" => call_fn_node = Some(cap.node),
                    "test_name" => test_name_node = Some(cap.node),
                    "_require" => is_require = true,
                    other => item_node = Some((other, cap.node)),
                }
            }

            let Some((tag, node)) = item_node else {
                continue;
            };

            if tag == "method" {
                extract_ts_method(node, name_node, &mut out);
                continue;
            }

            if tag == "field" {
                extract_ts_field(node, name_node, &mut out);
                continue;
            }

            if tag == "test_call" {
                if path_is_test {
                    extract_ts_test_call(node, call_fn_node, test_name_node, &mut out);
                }
                continue;
            }

            if matches!(tag, "import" | "module_call") {
                if (tag == "module_call" || node.parent().is_some_and(|p| p.kind() == "program"))
                    && let Some(spec) = source_node.and_then(|s| ts_module_specifier(s, src))
                    && !spec.is_empty()
                    && !spec.starts_with('/')
                    && (!is_require || !require_scopes.shadows(node, src))
                {
                    let normalized = ts_relative_target(dir_of(out.file().as_str()), &spec)
                        .map(|s| RepoPath::new(&s));
                    let display = normalized
                        .as_ref()
                        .map_or_else(|| spec.clone(), |p| p.to_string());
                    let type_only = if tag == "module_call" {
                        !is_require && is_ts_import_type(node)
                    } else {
                        ts_statement_is_type_only(node, src)
                    };
                    let explicit_type_only =
                        tag != "module_call" && ts_explicit_type_only(node, src);
                    let bindings = ts_bindings(node, src);
                    let named_imports = if tag == "import" {
                        ts_named_imports(node, src)
                    } else {
                        Vec::new()
                    };
                    let type_only_names = match &bindings {
                        Some(TypeScriptBindings::Import(names)) if !type_only => {
                            let values = ts_import_names(node, src, true);
                            names
                                .iter()
                                .filter(|name| {
                                    !values
                                        .iter()
                                        .any(|(_, source)| *source == Some(name.as_str()))
                                })
                                .cloned()
                                .collect()
                        }
                        _ => Vec::new(),
                    };
                    let import = if type_only || bindings.is_some() || !is_relative_ts_spec(&spec) {
                        ImportRef::TypeScriptPath {
                            raw: spec,
                            normalized,
                            bindings,
                            named_imports,
                            type_only_names,
                            type_only,
                            explicit_type_only,
                        }
                    } else {
                        ImportRef::RelativePath {
                            raw: spec,
                            normalized,
                        }
                    };
                    out.push_import(node, display, import);
                }
                continue;
            }

            let Some(exported) = ts_top_level_exported(node) else {
                continue;
            };

            if tag == "var_decl" {
                extract_ts_var_decl(node, exported, &mut functions, &mut out);
                continue;
            }

            let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                continue;
            };

            let (kind, body) = match tag {
                "function" => (DeclKind::Function, node.child_by_field_name("body")),
                "class" => (DeclKind::Class, node.child_by_field_name("body")),
                "interface" => (DeclKind::Interface, node.child_by_field_name("body")),
                "type_alias" => (DeclKind::TypeAlias, node.child_by_field_name("value")),
                "enum" => (DeclKind::Enum, node.child_by_field_name("body")),
                _ => continue,
            };

            if kind == DeclKind::Function {
                functions.insert(name.to_owned());
            }
            let sig = node_header_before(node, src, body);
            out.push_decl(
                DeclSpec::new(node, kind, name)
                    .public(exported)
                    .signature(sig),
            );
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
        resolve_request(ctx, import).files
    }
}

pub(crate) fn resolve_request(ctx: &ImportResolveCtx<'_>, import: &ImportRef) -> ImportResolution {
    let (raw, normalized, bindings, type_only_names, type_only) = match import {
        ImportRef::RelativePath { raw, normalized } => (raw, normalized, None, &[][..], false),
        ImportRef::TypeScriptPath {
            raw,
            normalized,
            bindings,
            type_only_names,
            type_only,
            ..
        } => (
            raw,
            normalized,
            bindings.as_ref(),
            type_only_names.as_slice(),
            *type_only,
        ),
        _ => return ImportResolution::default(),
    };
    let mut resolution = ImportResolution::default();
    if let Some(spec) = ts_external_specifier(import) {
        if let Some(file) = ctx
            .index
            .resolve_ts_workspace_specifier(ctx.from_file, spec, type_only)
        {
            return resolve_workspace_file(ctx, file, None, bindings, type_only_names, type_only);
        }
        if !type_only {
            resolution.add(
                ImportDestination::External(ExternalImport::TypeScriptPackage(spec.to_owned())),
                None,
            );
        }
        return resolution;
    }
    let target = if raw.is_empty() {
        normalized.as_ref().map(ToString::to_string)
    } else {
        ts_relative_target(dir_of(ctx.from_file), raw)
    };
    let Some(target) = target else {
        return resolution;
    };
    let Some(file) = resolve_module(ctx.index, ctx.from_file, &target, type_only) else {
        return resolution;
    };
    resolve_workspace_file(
        ctx,
        file,
        Some(target.as_str()),
        bindings,
        type_only_names,
        type_only,
    )
}

fn resolve_workspace_file(
    ctx: &ImportResolveCtx<'_>,
    file: String,
    target: Option<&str>,
    bindings: Option<&TypeScriptBindings>,
    type_only_names: &[String],
    type_only: bool,
) -> ImportResolution {
    let mut resolution = ImportResolution::default();
    // A direct import establishes a dependency even when no export binding is known.
    if ctx
        .index
        .ts_modules
        .get(&file)
        .is_none_or(|module| module.reexports.is_empty())
    {
        resolution.add(ImportDestination::File(file), None);
        return resolution;
    }

    let selections = match bindings {
        Some(TypeScriptBindings::Import(names)) => names
            .iter()
            .map(|name| (ExportSelection::Named(name), type_only_names.contains(name)))
            .collect(),
        Some(TypeScriptBindings::Reexport(exports)) => exports.sources_for(ExportSelection::All),
        None => vec![(ExportSelection::All, false)],
    };
    // Named imports through a directory entry point are attributed to their bindings.
    // Other imports and re-exports also depend on the targeted file itself.
    let retain_file = ctx.index.contains_file(&file)
        && (!matches!(bindings, Some(TypeScriptBindings::Import(_)))
            || target.is_some_and(|t| Path::new(&file).parent() != Some(Path::new(t))));
    let mut res = resolve_barrel(ctx, file.clone(), selections, retain_file, type_only);
    if target.is_none()
        && res.files.is_empty()
        && res.external.is_empty()
        && ctx.index.contains_file(&file)
    {
        res.add(ImportDestination::File(file), None);
    }
    res
}

fn ts_exports(node: Node<'_>, src: &[u8]) -> Option<TypeScriptExports> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find_map(|child| match child.kind() {
            "export_clause" => {
                let mut cursor = child.walk();
                let names = child
                    .named_children(&mut cursor)
                    .filter_map(|specifier| {
                        let name = specifier.child_by_field_name("name")?;
                        let alias = specifier.child_by_field_name("alias").unwrap_or(name);
                        Some(TypeScriptExport {
                            name: ts_export_name(alias, src)?.to_string(),
                            source: Some(ts_export_name(name, src)?.to_string()),
                            type_only: has_ts_keyword_child(specifier, src, "type"),
                        })
                    })
                    .collect();
                Some(TypeScriptExports::Named(names))
            }
            "namespace_export" => {
                let name = first_ts_child(child)?;
                Some(TypeScriptExports::Named(vec![TypeScriptExport {
                    name: ts_export_name(name, src)?.to_string(),
                    source: None,
                    type_only: false,
                }]))
            }
            _ => None,
        })
}

fn ts_import_names<'a>(
    node: Node<'_>,
    src: &'a [u8],
    value_only: bool,
) -> Vec<(&'a str, Option<&'a str>)> {
    if value_only && has_ts_keyword_child(node, src, "type") {
        return Vec::new();
    }
    let mut cursor = node.walk();
    let Some(clause) = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == "import_clause")
    else {
        return Vec::new();
    };
    let mut cursor = clause.walk();
    let mut names = Vec::new();
    for child in clause.named_children(&mut cursor) {
        match child.kind() {
            "identifier" => {
                if let Some(local) = ts_export_name(child, src) {
                    names.push((local, Some("default")));
                }
            }
            "namespace_import" => {
                if let Some(local) = first_ts_child(child).and_then(|n| ts_export_name(n, src)) {
                    names.push((local, None));
                }
            }
            "named_imports" => {
                let mut cursor = child.walk();
                names.extend(child.named_children(&mut cursor).filter_map(|specifier| {
                    if value_only && has_ts_keyword_child(specifier, src, "type") {
                        return None;
                    }
                    let name = specifier.child_by_field_name("name")?;
                    let alias = specifier.child_by_field_name("alias").unwrap_or(name);
                    Some((
                        ts_export_name(alias, src)?,
                        Some(ts_export_name(name, src)?),
                    ))
                }));
            }
            _ => {}
        }
    }
    names
}

fn ts_named_imports(node: Node<'_>, src: &[u8]) -> Vec<String> {
    let mut cursor = node.walk();
    let Some(clause) = node
        .named_children(&mut cursor)
        .find(|child| child.kind() == "import_clause")
    else {
        return Vec::new();
    };
    let mut cursor = clause.walk();
    let Some(named) = clause
        .named_children(&mut cursor)
        .find(|child| child.kind() == "named_imports")
    else {
        return Vec::new();
    };
    let mut cursor = named.walk();
    named
        .named_children(&mut cursor)
        .filter_map(|specifier| {
            let name = specifier.child_by_field_name("name")?;
            ts_export_name(name, src).map(str::to_owned)
        })
        .collect()
}

fn ts_bindings(node: Node<'_>, src: &[u8]) -> Option<TypeScriptBindings> {
    match node.kind() {
        "export_statement" => Some(TypeScriptBindings::Reexport(
            ts_exports(node, src).unwrap_or(TypeScriptExports::Star),
        )),
        "import_statement" => {
            let names = ts_import_names(node, src, false);
            if names.is_empty() {
                return None;
            }
            let sources = names
                .into_iter()
                .map(|(_, source)| source.map(str::to_owned))
                .collect::<Option<Vec<_>>>()?;
            Some(TypeScriptBindings::Import(sources))
        }
        _ => None,
    }
}

fn ts_explicit_type_only(node: Node<'_>, src: &[u8]) -> bool {
    if has_ts_keyword_child(node, src, "type") {
        return true;
    }
    // The pinned grammar recovers TS 5.x `export type * [as X]` as an ERROR
    // containing only `type`. Do not treat arbitrary parse errors as a modifier.
    if node.kind() != "export_statement" || !node.has_error() {
        return false;
    }
    let mut cursor = node.walk();
    let children: Vec<_> = node
        .children(&mut cursor)
        .filter(|child| !child.is_extra() || child.is_error())
        .collect();
    children
        .first()
        .is_some_and(|child| child.kind() == "export")
        && children
            .get(1)
            .is_some_and(|child| child.kind() == "ERROR" && child.utf8_text(src) == Ok("type"))
        && children
            .get(2)
            .is_some_and(|child| matches!(child.kind(), "*" | "namespace_export"))
}

fn ts_statement_is_type_only(node: Node<'_>, src: &[u8]) -> bool {
    if ts_explicit_type_only(node, src) {
        return true;
    }
    let specifiers = match first_ts_child(node) {
        Some(clause) if clause.kind() == "import_clause" => {
            let mut cursor = clause.walk();
            let mut bindings = clause
                .named_children(&mut cursor)
                .filter(|child| !child.is_extra());
            let Some(named) = bindings.next().filter(|n| n.kind() == "named_imports") else {
                return false;
            };
            if bindings.next().is_some() {
                return false;
            }
            named
        }
        Some(clause) if clause.kind() == "export_clause" => clause,
        _ => return false,
    };
    let mut cursor = specifiers.walk();
    let mut bindings = specifiers
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra())
        .peekable();
    bindings.peek().is_some() && bindings.all(|node| has_ts_keyword_child(node, src, "type"))
}

fn is_ts_import_type(mut node: Node<'_>) -> bool {
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "type_query" | "type_annotation" | "type_alias_declaration" => return true,
            "member_expression" | "subscript_expression"
                if parent.child_by_field_name("object") == Some(node) =>
            {
                node = parent;
            }
            _ => return false,
        }
    }
    false
}

fn ts_export_name<'a>(node: Node<'_>, src: &'a [u8]) -> Option<&'a str> {
    let text = node.utf8_text(src).ok()?;
    Some(if node.kind() == "string" {
        strip_quotes(text)
    } else {
        text
    })
}

fn first_ts_child(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|child| !child.is_extra())
}

pub(crate) fn package_declares_esm(source: &str) -> bool {
    // Parse the manifest as an object expression so nested keys and string contents cannot
    // be mistaken for the top-level module type.
    let source = format!("({})", source.trim_start_matches('\u{feff}'));
    let src = source.as_bytes();
    let object = parse_tree(&tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(), &source);
    let Some(root) = object
        .as_ref()
        .map(Tree::root_node)
        .filter(|root| !root.has_error() && root.named_child_count() == 1)
    else {
        return false;
    };
    let Some(object) = first_ts_child(root)
        .and_then(first_ts_child)
        .filter(|node| node.kind() == "parenthesized_expression")
        .and_then(first_ts_child)
        .filter(|node| node.kind() == "object")
    else {
        return false;
    };
    let json_string = |node: Node<'_>| {
        (node.kind() == "string" && src[node.start_byte()] == b'"')
            .then(|| ts_module_specifier(node, src))
            .flatten()
    };
    let mut cursor = object.walk();
    object
        .named_children(&mut cursor)
        .filter(|item| item.kind() == "pair")
        .filter(|pair| {
            pair.child_by_field_name("key")
                .and_then(json_string)
                .as_deref()
                == Some("type")
        })
        .last()
        .and_then(|pair| pair.child_by_field_name("value"))
        .and_then(json_string)
        .as_deref()
        == Some("module")
}

#[derive(Debug, Clone)]
struct TypeScriptReexport {
    specifier: String,
    line: usize,
    exports: TypeScriptExports,
    type_only: bool,
}

struct TypeScriptImportBinding<'a> {
    specifier: String,
    source: Option<&'a str>,
    type_only: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TypeScriptModule {
    local_exports: BTreeMap<String, String>,
    reexports: Vec<TypeScriptReexport>,
    exports_known: bool,
    parsed: bool,
}

impl TypeScriptModule {
    fn extract(root: Node<'_>, file: &str, src: &[u8]) -> Self {
        let explicit_esm = matches!(
            Path::new(file).extension().and_then(|ext| ext.to_str()),
            Some("mjs" | "mts")
        );
        let mut cursor = root.walk();
        let mut imports = BTreeMap::new();
        let mut es_module = explicit_esm;
        for node in root.named_children(&mut cursor) {
            match node.kind() {
                "import_statement" => {
                    if let Some(spec) = ts_module_source(node, src) {
                        es_module = true;
                        let values = ts_import_names(node, src, true);
                        for (local, source) in ts_import_names(node, src, false) {
                            imports.insert(
                                local,
                                TypeScriptImportBinding {
                                    specifier: spec.clone(),
                                    source,
                                    type_only: !values.contains(&(local, source)),
                                },
                            );
                        }
                    }
                }
                "export_statement" => es_module = true,
                _ => {}
            }
        }

        // Scripts can expose CommonJS exports, and parse errors can obscure ES module exports.
        let parsed = !root.has_error();
        let mut module = Self {
            exports_known: es_module && parsed,
            parsed,
            ..Self::default()
        };
        for node in root
            .named_children(&mut cursor)
            .filter(|n| n.kind() == "export_statement")
        {
            let line = node.start_position().row + 1;
            if let Some(spec) = ts_module_source(node, src) {
                module.reexports.push(TypeScriptReexport {
                    specifier: spec,
                    line,
                    exports: ts_exports(node, src).unwrap_or(TypeScriptExports::Star),
                    type_only: ts_statement_is_type_only(node, src),
                });
            } else if let Some(TypeScriptExports::Named(names)) = ts_exports(node, src) {
                for mut export in names {
                    export.type_only |= ts_statement_is_type_only(node, src);
                    module.export_binding(export, line, &imports);
                }
            } else if has_ts_keyword_child(node, src, "default") {
                let source = node
                    .child_by_field_name("value")
                    .map(unwrap_transparent_ts_expr)
                    .filter(|value| value.kind() == "identifier")
                    .and_then(|value| ts_export_name(value, src))
                    .filter(|name| imports.contains_key(name))
                    .or_else(|| ts_decl_names(node.child_by_field_name("declaration")?, src).next())
                    .map(str::to_owned);
                module.export_binding(
                    TypeScriptExport {
                        name: "default".into(),
                        source,
                        type_only: false,
                    },
                    line,
                    &imports,
                );
            } else if let Some(decl) = node.child_by_field_name("declaration") {
                module.local_exports.extend(
                    ts_decl_names(decl, src).map(|name| (name.to_owned(), name.to_owned())),
                );
            } else if !explicit_esm && has_ts_keyword_child(node, src, "=") {
                module.exports_known = false;
            }
        }
        module
    }

    fn export_binding(
        &mut self,
        mut export: TypeScriptExport,
        line: usize,
        imports: &BTreeMap<&str, TypeScriptImportBinding<'_>>,
    ) {
        if let Some(import) = export.source.as_deref().and_then(|name| imports.get(name)) {
            export.source = import.source.map(str::to_owned);
            export.type_only |= import.type_only;
            self.reexports.push(TypeScriptReexport {
                specifier: import.specifier.clone(),
                line,
                exports: TypeScriptExports::Named(vec![export]),
                type_only: import.type_only,
            });
        } else {
            let binding = export.source.unwrap_or_else(|| export.name.clone());
            self.local_exports.insert(export.name, binding);
        }
    }
}

fn unwrap_transparent_ts_expr(mut node: Node<'_>) -> Node<'_> {
    loop {
        let inner = match node.kind() {
            "parenthesized_expression"
            | "as_expression"
            | "satisfies_expression"
            | "non_null_expression" => first_ts_child(node),
            "type_assertion" => {
                let mut cursor = node.walk();
                node.named_children(&mut cursor)
                    .find(|child| !child.is_extra() && child.kind() != "type_arguments")
            }
            _ => return node,
        };
        let Some(inner) = inner else {
            return node;
        };
        node = inner;
    }
}

fn ts_module_source(node: Node<'_>, src: &[u8]) -> Option<String> {
    ts_module_specifier(node.child_by_field_name("source")?, src)
}

fn ts_module_specifier(node: Node<'_>, src: &[u8]) -> Option<String> {
    if node.has_error() {
        return None;
    }
    if node.kind() == "template_string" {
        let mut cursor = node.walk();
        if node
            .named_children(&mut cursor)
            .any(|child| child.kind() == "template_substitution")
        {
            return None;
        }
    }
    let text = node.utf8_text(src).ok()?;
    let raw = text.get(1..text.len().checked_sub(1)?)?;
    if !raw.contains(['\\', '\r']) {
        return Some(raw.to_owned());
    }

    // JS escapes can encode an astral character as two UTF-16 surrogate code units.
    let mut decoded = Vec::new();
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                if let Some(value) = ts_escape(&mut chars)? {
                    if let Ok(unit) = u16::try_from(value) {
                        decoded.push(unit);
                    } else {
                        decoded.extend_from_slice(char::from_u32(value)?.encode_utf16(&mut [0; 2]));
                    }
                }
            }
            '\r' => {
                chars.next_if_eq(&'\n');
                decoded.push(u16::from(b'\n'));
            }
            _ => decoded.extend_from_slice(ch.encode_utf16(&mut [0; 2])),
        }
    }
    String::from_utf16(&decoded).ok()
}

fn ts_escape(chars: &mut Peekable<Chars<'_>>) -> Option<Option<u32>> {
    let value = match chars.next()? {
        '\r' => {
            chars.next_if_eq(&'\n');
            return Some(None);
        }
        '\n' | '\u{2028}' | '\u{2029}' => return Some(None),
        'x' => ts_hex_escape(chars, 2)?,
        'u' if chars.next_if_eq(&'{').is_some() => {
            let mut value = chars.next()?.to_digit(16)?;
            loop {
                let digit = chars.next()?;
                if digit == '}' {
                    break value;
                }
                value = value.checked_mul(16)?.checked_add(digit.to_digit(16)?)?;
            }
        }
        'u' => ts_hex_escape(chars, 4)?,
        '0' if !chars.peek().is_some_and(char::is_ascii_digit) => 0,
        '0'..='9' => return None,
        'b' => 8,
        'f' => 12,
        'n' => 10,
        'r' => 13,
        't' => 9,
        'v' => 11,
        escaped => u32::from(escaped),
    };
    Some(Some(value))
}

fn ts_hex_escape(chars: &mut Peekable<Chars<'_>>, width: usize) -> Option<u32> {
    (0..width).try_fold(0, |value, _| Some(value * 16 + chars.next()?.to_digit(16)?))
}

fn ts_relative_target(dir: &str, spec: &str) -> Option<String> {
    is_relative_ts_spec(spec)
        .then(|| normalize_rel_path(dir, spec))
        .flatten()
}

fn ts_decl_names<'src, 'tree>(
    node: Node<'tree>,
    src: &'src [u8],
) -> impl Iterator<Item = &'src str> + use<'src, 'tree> {
    let mut pending = vec![node];
    std::iter::from_fn(move || {
        while let Some(node) = pending.pop() {
            match node.kind() {
                "lexical_declaration"
                | "variable_declaration"
                | "ambient_declaration"
                | "formal_parameters"
                | "array_pattern"
                | "object_pattern"
                | "rest_pattern" => {
                    let mut cursor = node.walk();
                    pending.extend(
                        node.named_children(&mut cursor)
                            .filter(|child| !child.is_extra()),
                    );
                }
                "identifier" | "type_identifier" | "shorthand_property_identifier_pattern" => {
                    return ts_export_name(node, src);
                }
                kind => {
                    let binding = match kind {
                        "pair_pattern" => node.child_by_field_name("value"),
                        "assignment_pattern" | "object_assignment_pattern" => {
                            node.child_by_field_name("left")
                        }
                        "required_parameter" | "optional_parameter" => node
                            .child_by_field_name("pattern")
                            .or_else(|| node.child_by_field_name("name")),
                        "nested_identifier" | "member_expression" => {
                            node.child_by_field_name("object")
                        }
                        "import_alias" | "import_require_clause" => first_ts_child(node),
                        _ => node.child_by_field_name("name"),
                    };
                    pending.extend(binding);
                }
            }
        }
        None
    })
}

#[derive(Default)]
struct RequireScopes {
    lexical: HashMap<usize, bool>,
    hoisted: HashMap<usize, bool>,
}

impl RequireScopes {
    fn shadows(&mut self, mut inner: Node<'_>, src: &[u8]) -> bool {
        while let Some(scope) = inner.parent() {
            let shadowed = match scope.kind() {
                "statement_block" | "switch_body" | "program" => {
                    *self
                        .lexical
                        .entry(scope.id())
                        .or_insert_with(|| ts_scope_declares_require(scope, src))
                        || (scope.kind() == "program" && self.has_hoisted_require(scope, src))
                }
                "catch_clause" => ts_binds_require(scope.child_by_field_name("parameter"), src),
                "for_statement" => ts_binds_require(
                    scope
                        .child_by_field_name("initializer")
                        .filter(|node| node.kind() == "lexical_declaration"),
                    src,
                ),
                "for_in_statement" => ts_for_in_binds_require(scope, src, &["let", "const"]),
                _ if ts_function_scope(scope) => {
                    let name = scope.child_by_field_name("name");
                    name != Some(inner)
                        && (ts_binds_require(name.filter(|name| name.kind() == "identifier"), src)
                            || ts_binds_require(scope.child_by_field_name("parameter"), src)
                            || ts_binds_require(scope.child_by_field_name("parameters"), src)
                            || (scope.child_by_field_name("body") == Some(inner)
                                && inner.kind() == "statement_block"
                                && self.has_hoisted_require(inner, src)))
                }
                "class_static_block" => self.has_hoisted_require(scope, src),
                _ => false,
            };
            if shadowed {
                return true;
            }
            inner = scope;
        }
        false
    }

    fn has_hoisted_require(&mut self, scope: Node<'_>, src: &[u8]) -> bool {
        *self.hoisted.entry(scope.id()).or_insert_with(|| {
            // `var` crosses statement blocks and loops up to its enclosing variable scope.
            let mut pending = vec![scope];
            while let Some(node) = pending.pop() {
                match node.kind() {
                    "variable_declaration" if ts_binds_require(Some(node), src) => return true,
                    "for_in_statement" if ts_for_in_binds_require(node, src, &["var"]) => {
                        return true;
                    }
                    kind if node != scope
                        && (ts_function_scope(node)
                            || matches!(
                                kind,
                                "ambient_declaration" | "class_static_block" | "internal_module"
                            )) =>
                    {
                        continue;
                    }
                    _ => {}
                }
                let mut cursor = node.walk();
                pending.extend(
                    node.named_children(&mut cursor)
                        .filter(|child| !child.is_extra()),
                );
            }
            false
        })
    }
}

fn ts_function_scope(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "function_declaration"
            | "function_expression"
            | "generator_function_declaration"
            | "generator_function"
            | "arrow_function"
            | "method_definition"
    )
}

fn ts_binds_require(node: Option<Node<'_>>, src: &[u8]) -> bool {
    node.is_some_and(|node| ts_decl_names(node, src).any(|name| name == "require"))
}

fn ts_for_in_binds_require(node: Node<'_>, src: &[u8], declaration_kinds: &[&str]) -> bool {
    node.child_by_field_name("kind")
        .is_some_and(|kind| declaration_kinds.contains(&kind.kind()))
        && ts_binds_require(node.child_by_field_name("left"), src)
}

fn ts_scope_declares_require(scope: Node<'_>, src: &[u8]) -> bool {
    let mut cursor = scope.walk();
    scope.named_children(&mut cursor).any(|stmt| {
        let declaration = if stmt.kind() == "export_statement" {
            let Some(decl) = stmt.child_by_field_name("declaration") else {
                return false;
            };
            decl
        } else {
            stmt
        };
        match declaration.kind() {
            "lexical_declaration"
            | "function_declaration"
            | "generator_function_declaration"
            | "class_declaration"
            | "abstract_class_declaration"
            | "enum_declaration"
            | "import_alias" => ts_binds_require(Some(declaration), src),
            "import_statement" => {
                ts_import_names(declaration, src, true)
                    .iter()
                    .any(|(local, _)| *local == "require")
                    || ts_binds_require(
                        first_ts_child(declaration)
                            .filter(|child| child.kind() == "import_require_clause"),
                        src,
                    )
            }
            "switch_case" | "switch_default" => ts_scope_declares_require(declaration, src),
            _ => false,
        }
    })
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ExportSelection<'a> {
    All,
    NonDefault,
    Named(&'a str),
}

impl<'a> ExportSelection<'a> {
    fn binding_name(self) -> Option<&'a str> {
        match self {
            Self::Named(name) => Some(name),
            Self::All | Self::NonDefault => None,
        }
    }
}

impl TypeScriptExports {
    fn explicitly_exports(&self, name: &str) -> bool {
        matches!(self, Self::Named(names) if names.iter().any(|export| export.name == name))
    }

    fn sources_for<'a>(
        &'a self,
        selection: ExportSelection<'a>,
    ) -> Vec<(ExportSelection<'a>, bool)> {
        use ExportSelection::{All, Named, NonDefault};
        match self {
            Self::Star => match selection {
                Named("default") => Vec::new(),
                All => vec![(NonDefault, false)],
                _ => vec![(selection, false)],
            },
            Self::Named(names) => names
                .iter()
                .filter(|export| match selection {
                    All => true,
                    NonDefault => export.name != "default",
                    Named(name) => export.name == name,
                })
                .map(|export| {
                    (
                        export.source.as_deref().map_or(All, Named),
                        export.type_only,
                    )
                })
                .collect(),
        }
    }
}

fn resolve_module(
    index: &SymbolIndex,
    from_file: &str,
    target: &str,
    type_only: bool,
) -> Option<String> {
    ts_request_candidates(target, type_only)
        .into_iter()
        .find(|candidate| {
            candidate != from_file
                && (index.contains_file(candidate) || index.ts_modules.contains_key(candidate))
        })
}

fn resolve_barrel(
    ctx: &ImportResolveCtx<'_>,
    file: String,
    selections: Vec<(ExportSelection<'_>, bool)>,
    retain_file: bool,
    type_only: bool,
) -> ImportResolution {
    let mut resolver = BarrelResolver {
        ctx,
        active: BTreeSet::new(),
        cache: BTreeMap::new(),
        cycle_cuts: 0,
    };
    let mut resolved = BTreeMap::new();
    for (selection, binding_type_only) in selections {
        if let Some(targets) =
            resolver.resolve(file.clone(), selection, type_only || binding_type_only)
        {
            merge_export_targets(&mut resolved, targets, false);
        }
    }
    if retain_file {
        resolved.insert((ImportDestination::File(file), None), (0, None));
    }
    let mut resolution = ImportResolution::default();
    for ((destination, _), (_, hop)) in resolved {
        resolution.add(
            destination,
            hop.map(|(barrel, line)| (barrel.to_owned(), line)),
        );
    }
    resolution
}

// Keep the shortest path to each origin, with ties in source order.
// Named exports carry a local binding so star branches can distinguish aliases within a file.
type ExportOrigin = (ImportDestination, Option<String>);
type ExportTargets<'a> = BTreeMap<ExportOrigin, (usize, Option<(&'a str, usize)>)>;
type ExportKey<'a> = (&'a str, ExportSelection<'a>, bool);

struct BarrelResolver<'a> {
    ctx: &'a ImportResolveCtx<'a>,
    active: BTreeSet<ExportKey<'a>>,
    cache: BTreeMap<ExportKey<'a>, Option<ExportTargets<'a>>>,
    cycle_cuts: usize,
}

impl<'a> BarrelResolver<'a> {
    /// An empty set means no export was found. `None` means the binding is ambiguous.
    fn resolve(
        &mut self,
        file: String,
        selection: ExportSelection<'a>,
        type_only: bool,
    ) -> Option<ExportTargets<'a>> {
        let ctx = self.ctx;
        if file == ctx.from_file {
            return Some(BTreeMap::new());
        }
        let Some((barrel, module)) = ctx.index.ts_modules.get_key_value(&file) else {
            return Some(BTreeMap::from([(
                (
                    ImportDestination::File(file),
                    selection.binding_name().map(str::to_owned),
                ),
                (0, None),
            )]));
        };
        let key = (barrel.as_str(), selection, type_only);
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        if !self.active.insert(key) {
            self.cycle_cuts += 1;
            return Some(BTreeMap::new());
        }
        let cycle_cuts = self.cycle_cuts;
        let result = self.resolve_routes(barrel, module, selection, type_only);
        self.active.remove(&key);
        // A path pruned by an ancestor may be usable from a different branch.
        if self.cycle_cuts == cycle_cuts && matches!(selection, ExportSelection::Named(_)) {
            self.cache.insert(key, result.clone());
        }
        result
    }

    fn resolve_routes(
        &mut self,
        barrel: &'a str,
        module: &'a TypeScriptModule,
        selection: ExportSelection<'a>,
        type_only: bool,
    ) -> Option<ExportTargets<'a>> {
        let local = match selection {
            ExportSelection::All => !module.local_exports.is_empty(),
            ExportSelection::NonDefault => {
                module.local_exports.keys().any(|name| name != "default")
            }
            ExportSelection::Named(name) => module.local_exports.contains_key(name),
        };
        let routes = &module.reexports;
        // An explicit binding wins over star exports, even if its destination is unavailable.
        let named = matches!(selection, ExportSelection::Named(_));
        let explicit = matches!(selection, ExportSelection::Named(name)
            if local || routes.iter().any(|route| route.exports.explicitly_exports(name)));
        let mut resolved = BTreeMap::new();
        for route in routes {
            let star = route.exports == TypeScriptExports::Star;
            if explicit && star {
                continue;
            }
            for (source, binding_type_only) in route.exports.sources_for(selection) {
                let route_type_only = type_only || route.type_only || binding_type_only;
                let specifier = &route.specifier;
                let mut targets = if is_bare_ts_spec(specifier) {
                    if let Some(target) = self.ctx.index.resolve_ts_workspace_specifier(
                        barrel,
                        specifier,
                        route_type_only,
                    ) {
                        match self.resolve(target, source, route_type_only) {
                            Some(targets) => targets,
                            None if named => return None,
                            None => continue,
                        }
                    } else {
                        if route_type_only {
                            continue;
                        }
                        BTreeMap::from([(
                            (
                                ImportDestination::External(ExternalImport::TypeScriptPackage(
                                    specifier.clone(),
                                )),
                                source.binding_name().map(str::to_owned),
                            ),
                            (0, None),
                        )])
                    }
                } else {
                    let Some(target) =
                        ts_relative_target(dir_of(barrel), specifier).and_then(|spec| {
                            resolve_module(self.ctx.index, barrel, &spec, route_type_only)
                        })
                    else {
                        continue;
                    };
                    match self.resolve(target, source, route_type_only) {
                        Some(targets) => targets,
                        None if named => return None,
                        None => continue,
                    }
                };
                if named && star && conflicting_workspace_exports(&resolved, &targets) {
                    return None;
                }
                for (depth, hop) in targets.values_mut() {
                    *depth += 1;
                    *hop = Some((barrel, route.line));
                }
                merge_export_targets(&mut resolved, targets, named);
            }
        }
        let exports_known = module.exports_known
            || (module.parsed
                && matches!(
                    Path::new(barrel).extension().and_then(|ext| ext.to_str()),
                    Some("js" | "jsx")
                )
                && self.ctx.index.file_is_esm_package(barrel));
        if (local && (resolved.is_empty() || self.ctx.index.contains_file(barrel)))
            || (routes.is_empty() && (!exports_known || selection == ExportSelection::All))
        {
            let binding = selection
                .binding_name()
                .map(|name| module.local_exports.get(name).map_or(name, String::as_str));
            resolved.insert(
                (
                    ImportDestination::File(barrel.to_owned()),
                    binding.map(str::to_owned),
                ),
                (0, None),
            );
        }
        Some(resolved)
    }
}

fn conflicting_workspace_exports(left: &ExportTargets<'_>, right: &ExportTargets<'_>) -> bool {
    // External star exports are candidates because their exported names aren't indexed.
    let workspace = |(target, _): &&ExportOrigin| matches!(target, ImportDestination::File(_));
    let mut left = left.keys().filter(workspace).peekable();
    let mut right = right.keys().filter(workspace).peekable();
    left.peek().is_some() && right.peek().is_some() && left.ne(right)
}

fn merge_export_targets<'a>(
    resolved: &mut ExportTargets<'a>,
    targets: ExportTargets<'a>,
    keep_bindings: bool,
) {
    for ((file, binding), target) in targets {
        let origin = (file, if keep_bindings { binding } else { None });
        let entry = resolved.entry(origin).or_insert(target);
        if target.0 < entry.0 {
            *entry = target;
        }
    }
}

/// Candidate repo-relative file paths for a normalized TypeScript import target,
/// in type-resolution precedence order. Explicit extensions use companion files before JavaScript.
/// Other targets try the exact path, then file candidates before directory indexes.
///
/// An empty normalized path targets a repository root index file.
#[must_use]
pub fn ts_import_candidates(ts_path: &str) -> Vec<String> {
    ts_request_candidates(ts_path, true)
}

fn ts_request_candidates(ts_path: &str, type_only: bool) -> Vec<String> {
    let raw = normalize_repo_path(ts_path);
    let extensions = LanguageId::TypeScript
        .extensions()
        .iter()
        .copied()
        .chain(["d.ts"]);
    if raw.is_empty() {
        return extensions.map(|ext| format!("index.{ext}")).collect();
    }
    if let Some(candidates) = raw.rsplit_once('.').and_then(|(stem, ext)| {
        let (sources, declaration, scripts): (&[_], _, &[_]) = match ext {
            "js" => (&["ts", "tsx"], "d.ts", &["js", "jsx"]),
            "jsx" => (&["tsx", "ts"], "d.ts", &["jsx", "js"]),
            "mjs" => (&["mts"], "d.mts", &["mjs"]),
            "cjs" => (&["cts"], "d.cts", &["cjs"]),
            "ts" => (&["ts"], "d.ts", &[]),
            "tsx" => (&["tsx"], "d.ts", &[]),
            "mts" => (&["mts"], "d.mts", &[]),
            "cts" => (&["cts"], "d.cts", &[]),
            _ => return None,
        };
        Some(
            sources
                .iter()
                .copied()
                .chain(type_only.then_some(declaration))
                .chain(scripts.iter().copied())
                .chain((!type_only).then_some(declaration))
                .map(|ext| format!("{stem}.{ext}"))
                .collect(),
        )
    }) {
        return candidates;
    }
    std::iter::once(raw.to_string())
        .chain(extensions.clone().map(|ext| format!("{raw}.{ext}")))
        .chain(extensions.map(|ext| format!("{raw}/index.{ext}")))
        .collect()
}

fn is_tsx(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("tsx" | "jsx")
    )
}

fn is_relative_ts_spec(spec: &str) -> bool {
    spec == "." || spec == ".." || spec.starts_with("./") || spec.starts_with("../")
}

fn is_bare_ts_spec(spec: &str) -> bool {
    !spec.is_empty() && !spec.starts_with('/') && !is_relative_ts_spec(spec)
}

/// Return the decoded bare specifier of a TypeScript or JavaScript import.
///
/// The import retains its type-only flag separately from the specifier.
#[must_use]
pub fn ts_external_specifier(import: &ImportRef) -> Option<&str> {
    match import {
        ImportRef::TypeScriptPath {
            raw,
            normalized: None,
            ..
        } if is_bare_ts_spec(raw) => Some(raw),
        _ => None,
    }
}

fn ts_module(path: &Path) -> String {
    let mut parts = path_module_parts(path, LanguageId::TypeScript.extensions());
    let stem = parts.pop().unwrap_or_default();
    if parts.is_empty() || stem != "index" {
        parts.push(stem);
    }
    parts.join("::")
}

#[must_use]
pub fn ts_path_is_test(path: &Path) -> bool {
    if path_is_test_or_bench(path) {
        return true;
    }
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(|name| {
            LanguageId::TypeScript
                .extensions()
                .iter()
                .find_map(|ext| name.strip_suffix(ext)?.strip_suffix('.'))
        })
        .is_some_and(|stem| stem.ends_with(".test") || stem.ends_with(".spec"))
}

fn ts_top_level_exported(node: Node<'_>) -> Option<bool> {
    let parent = node.parent()?;
    match parent.kind() {
        "program" => Some(false),
        "export_statement" => parent
            .parent()
            .filter(|gp| gp.kind() == "program")
            .map(|_| true),
        _ => None,
    }
}

fn extract_ts_var_decl(
    node: Node<'_>,
    exported: bool,
    functions: &mut BTreeSet<String>,
    out: &mut SpanBuilder<'_>,
) {
    let src = out.source();
    let is_const = node.kind() == "lexical_declaration"
        && node
            .child(0)
            .and_then(|kw| kw.utf8_text(src).ok())
            .is_some_and(|kw| kw == "const");

    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.kind() != "variable_declarator" {
            continue;
        }
        let Some(name_node) = child
            .child_by_field_name("name")
            .filter(|n| n.kind() == "identifier")
        else {
            continue;
        };
        let Ok(name) = name_node.utf8_text(src) else {
            continue;
        };
        let val = child.child_by_field_name("value");
        if let Some(fn_val) = val.and_then(|v| ts_callable_initializer(v, src, functions)) {
            functions.insert(name.to_owned());
            let sig = node_header_before(child, src, fn_val.child_by_field_name("body"));
            out.push_decl(
                DeclSpec::new(child, DeclKind::Function, name)
                    .public(exported)
                    .signature(sig),
            );
        } else {
            let kind = if is_const {
                DeclKind::Const
            } else {
                DeclKind::Static
            };
            let sig = node_header_before(child, src, None);
            out.push_decl(
                DeclSpec::new(child, kind, name)
                    .public(exported)
                    .signature(sig),
            );
        }
    }
}

struct ClassMember<'a> {
    class_name: &'a str,
    name: &'a str,
    public: bool,
}

fn class_member<'a>(
    member: Node<'_>,
    name_node: Option<Node<'_>>,
    src: &'a [u8],
) -> Option<ClassMember<'a>> {
    let body = member.parent().filter(|p| p.kind() == "class_body")?;
    let class = body
        .parent()
        .filter(|p| matches!(p.kind(), "class_declaration" | "abstract_class_declaration"))?;
    let exported = ts_top_level_exported(class)?;
    let class_name = class.child_by_field_name("name")?.utf8_text(src).ok()?;
    let name = name_node?.utf8_text(src).ok()?;
    let private = name.starts_with('#')
        || has_child_text(member, src, "accessibility_modifier", |t| {
            matches!(t, "private" | "protected")
        });
    Some(ClassMember {
        class_name,
        name,
        public: exported && !private,
    })
}

fn extract_ts_method(member: Node<'_>, name_node: Option<Node<'_>>, out: &mut SpanBuilder<'_>) {
    let src = out.source();
    let Some(ClassMember {
        class_name,
        name: mname,
        public,
    }) = class_member(member, name_node, src)
    else {
        return;
    };
    if mname == "constructor" {
        return;
    }
    let is_setter = has_ts_keyword_child(member, src, "set");
    let qualified = if is_setter {
        format!("{class_name}::set_{mname}")
    } else {
        format!("{class_name}::{mname}")
    };
    let sig = node_header_before(member, src, member.child_by_field_name("body"));
    out.push_decl(
        DeclSpec::new(member, DeclKind::Method, mname)
            .qualified(qualified)
            .public(public)
            .signature(sig),
    );
}

fn has_ts_keyword_child(node: Node<'_>, src: &[u8], kw: &str) -> bool {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .any(|c| !c.is_named() && c.utf8_text(src) == Ok(kw))
}

fn extract_ts_field(member: Node<'_>, name_node: Option<Node<'_>>, out: &mut SpanBuilder<'_>) {
    let src = out.source();
    let Some(ClassMember {
        class_name,
        name: fname,
        public,
    }) = class_member(member, name_node, src)
    else {
        return;
    };
    let val = member.child_by_field_name("value");
    let (kind, body) = if let Some(fn_val) = val.and_then(|v| ts_fn_value_node(v, src)) {
        (DeclKind::Method, fn_val.child_by_field_name("body"))
    } else {
        (DeclKind::Static, None)
    };
    let sig = node_header_before(member, src, body);
    out.push_decl(
        DeclSpec::new(member, kind, fname)
            .qualified(format!("{class_name}::{fname}"))
            .public(public)
            .signature(sig),
    );
}

fn is_ts_fn_expr(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "arrow_function" | "function_expression" | "generator_function"
    )
}

// A bare wrapper taking one callable is a common higher-order function pattern.
// Member calls such as items.map(callback) usually produce data instead.
fn ts_callable_initializer<'tree>(
    value: Node<'tree>,
    src: &[u8],
    functions: &BTreeSet<String>,
) -> Option<Node<'tree>> {
    let mut node = unwrap_transparent_ts_expr(value);
    if let Some(body) = ts_effect_fn_expr(node, src) {
        return Some(body);
    }
    while node.kind() == "call_expression"
        && node.child_by_field_name("function")?.kind() == "identifier"
    {
        let args = node.child_by_field_name("arguments")?;
        if args.named_child_count() != 1 {
            return None;
        }
        node = unwrap_transparent_ts_expr(first_ts_child(args)?);
    }
    (is_ts_fn_expr(node)
        || (node.kind() == "identifier" && functions.contains(node.utf8_text(src).ok()?)))
    .then_some(node)
}

fn ts_fn_value_node<'tree>(val: Node<'tree>, src: &[u8]) -> Option<Node<'tree>> {
    if is_ts_fn_expr(val) {
        return Some(val);
    }
    ts_effect_fn_expr(val, src)
}

fn ts_effect_fn_expr<'tree>(node: Node<'tree>, src: &[u8]) -> Option<Node<'tree>> {
    if node.kind() != "call_expression" {
        return None;
    }
    let callee = node.child_by_field_name("function")?;
    let curried = callee.kind() == "call_expression";
    let member = if curried {
        callee.child_by_field_name("function")?
    } else {
        callee
    };
    if member.kind() != "member_expression"
        || member.child_by_field_name("object")?.utf8_text(src).ok()? != "Effect"
    {
        return None;
    }
    let property = member
        .child_by_field_name("property")?
        .utf8_text(src)
        .ok()?;
    if property != "fn" && (curried || property != "fnUntraced") {
        return None;
    }
    // An inner call with a body already defines a function. The outer call invokes it.
    if curried {
        let config = first_ts_child(callee.child_by_field_name("arguments")?)?;
        if is_ts_fn_expr(unwrap_transparent_ts_expr(config)) {
            return None;
        }
    }
    let args = node.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    let mut args = args.named_children(&mut cursor).filter(|n| !n.is_extra());
    let first = unwrap_transparent_ts_expr(args.next()?);
    // The { self } overload puts the body second. Later callbacks are pipeline steps.
    let body = if curried && first.kind() == "object" {
        unwrap_transparent_ts_expr(args.next()?)
    } else {
        first
    };
    is_ts_fn_expr(body).then_some(body)
}

fn ts_member_chain<'a>(mut node: Node<'_>, src: &'a [u8]) -> Option<Vec<&'a str>> {
    let mut parts = Vec::new();
    loop {
        match node.kind() {
            "identifier" => {
                parts.push(node.utf8_text(src).ok()?);
                parts.reverse();
                return Some(parts);
            }
            "member_expression" => {
                let prop = node.child_by_field_name("property")?;
                if prop.kind() != "property_identifier" {
                    return None;
                }
                parts.push(prop.utf8_text(src).ok()?);
                node = node.child_by_field_name("object")?;
            }
            _ => return None,
        }
    }
}

fn valid_ts_modifiers(modifiers: &[&str], allow_fails: bool) -> bool {
    let (mut selection, mut scheduling, mut fails) = (false, false, false);
    for modifier in modifiers {
        match *modifier {
            "only" | "skip" if !selection => selection = true,
            "concurrent" | "sequential" if !scheduling => scheduling = true,
            "fails" if allow_fails && !fails => fails = true,
            _ => return false,
        }
    }
    true
}

fn is_ts_test_callee(chain: &[&str]) -> bool {
    let ["it" | "test", rest @ ..] = chain else {
        return chain == ["Deno", "test"];
    };
    match rest {
        ["effect" | "scoped" | "live" | "scopedLive", suffix @ ..] => {
            matches!(suffix, [] | ["only" | "skip" | "fails" | "prop"])
        }
        ["prop"] => true,
        _ => valid_ts_modifiers(rest, true),
    }
}

fn is_ts_suite_callee(func: Node<'_>, src: &[u8]) -> bool {
    if let Some(chain) = ts_member_chain(func, src) {
        return match chain.as_slice() {
            ["describe", rest @ ..] => valid_ts_modifiers(rest, false),
            _ => false,
        };
    }
    if func.kind() == "call_expression"
        && let Some(inner_fn) = func.child_by_field_name("function")
        && let Some(chain) = ts_member_chain(inner_fn, src)
    {
        return matches!(chain.as_slice(), ["layer"] | ["it" | "test", "layer"]);
    }
    false
}

fn extract_ts_test_call(
    call: Node<'_>,
    call_fn: Option<Node<'_>>,
    test_name: Option<Node<'_>>,
    out: &mut SpanBuilder<'_>,
) {
    let src = out.source();
    let Some(fn_node) = call_fn else {
        return;
    };
    let Some(chain) = ts_member_chain(fn_node, src) else {
        return;
    };
    if !is_ts_test_callee(&chain) {
        return;
    }
    let Some(raw_title) = test_name.and_then(|n| n.utf8_text(src).ok()) else {
        return;
    };
    let title = strip_quotes(raw_title);
    let leaf = slugify_ts_test_name(title);
    if leaf.is_empty() {
        return;
    }

    // Collect enclosing `describe("...")` and `@effect/vitest` `layer(...)("...")` blocks
    // so nested suites get unique qualified test slugs.
    let mut suites = Vec::new();
    let mut cur = call.parent();
    while let Some(anc) = cur {
        if anc.kind() == "call_expression"
            && anc
                .child_by_field_name("function")
                .is_some_and(|func| is_ts_suite_callee(func, src))
            && let Some(args) = anc.child_by_field_name("arguments")
            && let Some(first_str) = first_ts_child(args)
                .filter(|n| n.kind() == "string")
                .and_then(|n| n.utf8_text(src).ok())
        {
            let slug = slugify_ts_test_name(strip_quotes(first_str));
            if !slug.is_empty() {
                suites.push(slug);
            }
        }
        cur = anc.parent();
    }
    suites.reverse();
    let qualified = if suites.is_empty() {
        leaf.clone()
    } else {
        format!("{}::{leaf}", suites.join("::"))
    };
    out.push_decl(
        DeclSpec::new(call, DeclKind::Function, &leaf)
            .qualified(qualified)
            .test(true),
    );
}

fn slugify_ts_test_name(raw: &str) -> String {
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
