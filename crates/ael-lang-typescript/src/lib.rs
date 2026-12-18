//! TypeScript and JavaScript Tree-sitter query adapter and import resolver.

mod ts_resolver;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::iter::Peekable;
use std::path::Path;
use std::str::Chars;
use std::sync::{Arc, LazyLock, OnceLock};

use tree_sitter::{Language as TsLanguage, Node, Tree};
use tree_sitter_typescript::{LANGUAGE_TSX, LANGUAGE_TYPESCRIPT};

use ael_ast::core::{
    self, CoreLanguageConventions, ImportData, ImportFlags, LanguageMeta, ProjectModelId,
    RegistryBuilder, SyntaxRules, enclosing_dirs, slash_prefix_matches,
};
use ael_ast::model::{
    DeclKind, ExternalImport, ImportDestination, ImportMention, ImportRef, ImportResolution,
    LanguageCapabilities, LanguageMaturity, RepoPath, SignatureMode, SymbolSpan, TypeOnlyOrigin,
};
use ael_ast::paths::{dir_of, normalize_rel_path, normalize_repo_path};
use ael_ast::query::{
    DeclSpec, SpanBuilder, has_child_text, hash_token, node_header_before, path_module_parts,
    strip_quotes,
};
use ael_ast::resolve::{LookupMode, ResolutionIssue, ResolutionOutcome, Tier};
use ael_project_npm::{self as shared_npm, NPM_MODEL_ID, NpmModel};

use ts_resolver::TsWorkspaceResolver;

/// Names requested from a TypeScript or JavaScript module.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TypeScriptBindings {
    Import(Vec<String>),
    Reexport(TypeScriptExports),
}

/// Exports forwarded to an importing module by one export statement.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TypeScriptExports {
    Named(Vec<Binding>),
    Star,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Binding {
    name: String,
    /// Name in the source module, or `None` for a namespace binding.
    source: Option<String>,
    type_only: bool,
}

struct ImportResolveCtx<'a> {
    from_file: &'a str,
    index: &'a Cx<'a>,
    issue: std::cell::Cell<Option<ResolutionIssue>>,
}

impl<'a> ImportResolveCtx<'a> {
    fn new(index: &'a Cx<'a>, span: &'a SymbolSpan) -> Self {
        Self {
            from_file: &span.file,
            index,
            issue: Default::default(),
        }
    }

    fn workspace(&self, file: &str, spec: &str, type_only: bool) -> Option<String> {
        let cx = self.index;
        let npm = &cx.models.get::<NpmModel>().data;
        if npm.ts_package_manifests.is_empty()
            && npm.ts_configs.is_empty()
            && npm.pnpm_workspace_globs.is_none()
        {
            return None;
        }
        if let Some(dirs) = npm.packages.get(shared_npm::split_npm_package(spec).0)
            && dirs.len() > 1
        {
            self.issue.set(Some(ResolutionIssue::Ambiguous {
                candidates: dirs.clone(),
            }));
            return None;
        }
        let resolver = cx.state.ts_resolver.get_or_init(|| {
            let files = cx
                .files
                .production_files()
                .chain(cx.slot_files().map(|(path, _, _)| path));
            Arc::new(TsWorkspaceResolver::from_parts(files, npm))
        });
        match resolver.resolve(file, spec, type_only) {
            Ok(path) => path.filter(|p| cx.files.contains_production(p) || cx.has_slot_file(p)),
            Err(()) => {
                self.issue
                    .set(Some(ResolutionIssue::Unresolved { hint: None }));
                None
            }
        }
    }
}

#[derive(Clone, Copy)]
struct TsKindIds {
    function_declaration: u16,
    generator_function_declaration: u16,
    lexical_declaration: u16,
    variable_declaration: u16,
    class_declaration: u16,
    abstract_class_declaration: u16,
    class_body: u16,
    method_definition: u16,
    abstract_method_signature: u16,
    public_field_definition: u16,
    interface_declaration: u16,
    type_alias_declaration: u16,
    enum_declaration: u16,
    import_statement: u16,
    export_statement: u16,
    import_require_clause: u16,
    call_expression: u16,
    identifier: u16,
    type_identifier: u16,
    string: u16,
    template_string: u16,
    import_expr: u16,
}

impl TsKindIds {
    fn new(lang: &TsLanguage) -> Self {
        let named = |k| lang.id_for_node_kind(k, true);
        Self {
            function_declaration: named("function_declaration"),
            generator_function_declaration: named("generator_function_declaration"),
            lexical_declaration: named("lexical_declaration"),
            variable_declaration: named("variable_declaration"),
            class_declaration: named("class_declaration"),
            abstract_class_declaration: named("abstract_class_declaration"),
            class_body: named("class_body"),
            method_definition: named("method_definition"),
            abstract_method_signature: named("abstract_method_signature"),
            public_field_definition: named("public_field_definition"),
            interface_declaration: named("interface_declaration"),
            type_alias_declaration: named("type_alias_declaration"),
            enum_declaration: named("enum_declaration"),
            import_statement: named("import_statement"),
            export_statement: named("export_statement"),
            import_require_clause: named("import_require_clause"),
            call_expression: named("call_expression"),
            identifier: named("identifier"),
            type_identifier: named("type_identifier"),
            string: named("string"),
            template_string: named("template_string"),
            import_expr: named("import"),
        }
    }
}

static TS_KINDS: LazyLock<TsKindIds> =
    LazyLock::new(|| TsKindIds::new(&LANGUAGE_TYPESCRIPT.into()));
static TSX_KINDS: LazyLock<TsKindIds> = LazyLock::new(|| TsKindIds::new(&LANGUAGE_TSX.into()));

/// Tree-sitter language adapter for TypeScript and JavaScript.
#[derive(Debug, Default, Clone, Copy)]
pub struct TypeScriptLang;

fn emit_ts_import(
    node: Node<'_>,
    source_node: Node<'_>,
    is_module_call: bool,
    is_require: bool,
    src: &[u8],
    require_scopes: &mut RequireScopes,
    out: &mut SpanBuilder<'_>,
) {
    if is_module_call && source_node.parent().and_then(first_ts_child) != Some(source_node) {
        return;
    }
    let Some(spec) = ts_module_specifier(source_node, src) else {
        return;
    };
    if spec.is_empty() || spec.starts_with('/') || (is_require && require_scopes.shadows(node, src))
    {
        return;
    }
    let normalized =
        ts_relative_target(dir_of(out.file().as_str()), &spec).map(|s| RepoPath::new(&s));
    let display = normalized
        .as_ref()
        .map_or_else(|| spec.clone(), |p| p.to_string());
    let type_only = if is_module_call {
        !is_require && is_ts_import_type(node)
    } else {
        ts_statement_is_type_only(node, src)
    };
    let mut named_imports = Vec::new();
    let imports = ts_imports(node, src, Some(&mut named_imports));
    let mut type_only_names = Vec::new();
    let bindings = if node.kind() == "export_statement" {
        Some(TypeScriptBindings::Reexport(
            ts_exports(node, src).unwrap_or(TypeScriptExports::Star),
        ))
    } else if !imports.is_empty() && imports.iter().all(|i| i.source.is_some()) {
        if !type_only {
            type_only_names = imports
                .iter()
                .filter(|i| {
                    i.type_only && !imports.iter().any(|v| !v.type_only && v.source == i.source)
                })
                .filter_map(|i| i.source.clone())
                .collect();
        }
        Some(TypeScriptBindings::Import(
            imports.into_iter().filter_map(|i| i.source).collect(),
        ))
    } else {
        None
    };
    let mut flags = ImportFlags::EMPTY;
    if !is_module_call && has_ts_keyword_child(node, src, "type") {
        flags = flags.union(ImportFlags::EXPLICIT_TYPE_DECL);
    }
    if is_relative_ts_spec(&spec) {
        flags = flags.union(ImportFlags::RELATIVE);
    }
    let mode = if type_only {
        LookupMode::Type
    } else {
        LookupMode::Value
    };
    let import = ImportRef::simple(TYPESCRIPT_META.id, spec)
        .with_mode(mode)
        .with_flags(flags)
        .with_named_symbols(named_imports)
        .with_data(TsImportData {
            key: format!("{normalized:?}{bindings:?}{type_only_names:?}"),
            normalized,
            bindings,
            type_only_names,
        });
    out.push_import(node, display, import);
}

fn scan_ts_nested_calls(
    root: Node<'_>,
    ids: &TsKindIds,
    src: &[u8],
    path_is_test: bool,
    scan_calls: bool,
    require_scopes: &mut RequireScopes,
    out: &mut SpanBuilder<'_>,
) {
    let mut cursor = root.walk();
    let mut reached_root = false;
    while !reached_root {
        let node = cursor.node();
        let kind_id = node.kind_id();
        if kind_id == ids.import_require_clause {
            if let Some(source_node) = node
                .child_by_field_name("source")
                .filter(|s| s.kind_id() == ids.string)
            {
                emit_ts_import(node, source_node, false, false, src, require_scopes, out);
            }
        } else if kind_id == ids.call_expression
            && let Some(func) = node.child_by_field_name("function")
            && let Some(args) = node.child_by_field_name("arguments")
            && let Some(first_arg) = first_ts_child(args)
        {
            let first_kind = first_arg.kind_id();
            if path_is_test && first_kind == ids.string {
                extract_ts_test_call(node, func, first_arg, out);
            }
            if scan_calls && (first_kind == ids.string || first_kind == ids.template_string) {
                let func_kind = func.kind_id();
                if func_kind == ids.import_expr {
                    emit_ts_import(node, first_arg, true, false, src, require_scopes, out);
                } else if func_kind == ids.identifier && &src[func.byte_range()] == b"require" {
                    emit_ts_import(node, first_arg, true, true, src, require_scopes, out);
                }
            }
        }

        if cursor.goto_first_child() {
            continue;
        }
        if node == root {
            break;
        }
        if cursor.goto_next_sibling() {
            continue;
        }
        loop {
            if !cursor.goto_parent() || cursor.node() == root {
                reached_root = true;
                break;
            }
            if cursor.goto_next_sibling() {
                break;
            }
        }
    }
}

fn extract_ts_top_decl(
    node: Node<'_>,
    exported: bool,
    ids: &TsKindIds,
    src: &[u8],
    functions: &mut BTreeSet<String>,
    out: &mut SpanBuilder<'_>,
) {
    let kind_id = node.kind_id();
    if kind_id == ids.lexical_declaration || kind_id == ids.variable_declaration {
        extract_ts_var_decl(node, exported, functions, out);
        return;
    }
    let (kind, expected_name_kind, body) =
        if kind_id == ids.function_declaration || kind_id == ids.generator_function_declaration {
            (
                DeclKind::Function,
                ids.identifier,
                node.child_by_field_name("body"),
            )
        } else if kind_id == ids.class_declaration || kind_id == ids.abstract_class_declaration {
            (
                DeclKind::Class,
                ids.type_identifier,
                node.child_by_field_name("body"),
            )
        } else if kind_id == ids.interface_declaration {
            (
                DeclKind::Interface,
                ids.type_identifier,
                node.child_by_field_name("body"),
            )
        } else if kind_id == ids.type_alias_declaration {
            (
                DeclKind::TypeAlias,
                ids.type_identifier,
                node.child_by_field_name("value"),
            )
        } else if kind_id == ids.enum_declaration {
            (
                DeclKind::Enum,
                ids.identifier,
                node.child_by_field_name("body"),
            )
        } else {
            return;
        };

    let Some(name_node) = node
        .child_by_field_name("name")
        .filter(|n| n.kind_id() == expected_name_kind)
    else {
        return;
    };
    let Ok(name) = name_node.utf8_text(src) else {
        return;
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

    if kind == DeclKind::Class
        && let Some(class_body) = body.filter(|b| b.kind_id() == ids.class_body)
    {
        let mut member_cursor = class_body.walk();
        for member in class_body.named_children(&mut member_cursor) {
            let mk = member.kind_id();
            let is_method = mk == ids.method_definition || mk == ids.abstract_method_signature;
            if is_method || mk == ids.public_field_definition {
                let member_name = member.child_by_field_name("name");
                if let Some(decl) = class_member(member, member_name, src, is_method) {
                    out.push_decl(decl);
                }
            }
        }
    }
}

fn extract_symbols(path: &Path, source: &str, tree: &Tree, ids: &TsKindIds) -> Vec<SymbolSpan> {
    let mut out = SpanBuilder::new(
        ael_ast::core::Language::syntax(&TypeScriptLang),
        path,
        ts_module(path),
        source,
    );

    let mut functions = BTreeSet::new();
    let path_is_test = TYPESCRIPT_META.is_test_path(path);
    out.test_verifiers_only = path_is_test;
    let src = source.as_bytes();
    let mut require_scopes = RequireScopes::default();
    let root = tree.root_node();
    let mut root_cursor = root.walk();

    for stmt in root.named_children(&mut root_cursor) {
        let kind_id = stmt.kind_id();
        if kind_id == ids.import_statement {
            if let Some(source_node) = stmt
                .child_by_field_name("source")
                .filter(|s| s.kind_id() == ids.string)
            {
                emit_ts_import(
                    stmt,
                    source_node,
                    false,
                    false,
                    src,
                    &mut require_scopes,
                    &mut out,
                );
            } else if memchr::memmem::find(&src[stmt.byte_range()], b"require").is_some() {
                scan_ts_nested_calls(stmt, ids, src, false, false, &mut require_scopes, &mut out);
            }
            continue;
        }

        if kind_id == ids.export_statement {
            if let Some(source_node) = stmt
                .child_by_field_name("source")
                .filter(|s| s.kind_id() == ids.string)
            {
                emit_ts_import(
                    stmt,
                    source_node,
                    false,
                    false,
                    src,
                    &mut require_scopes,
                    &mut out,
                );
                continue;
            }
            let mut exp_cursor = stmt.walk();
            for child in stmt.named_children(&mut exp_cursor) {
                extract_ts_top_decl(child, true, ids, src, &mut functions, &mut out);
            }
        } else {
            extract_ts_top_decl(stmt, false, ids, src, &mut functions, &mut out);
        }

        let slice = &src[stmt.byte_range()];
        let has_require = memchr::memmem::find(slice, b"require").is_some();
        let has_import = memchr::memmem::find(slice, b"import").is_some();
        let scan_calls = has_require || has_import;
        if path_is_test || scan_calls {
            scan_ts_nested_calls(
                stmt,
                ids,
                src,
                path_is_test,
                scan_calls,
                &mut require_scopes,
                &mut out,
            );
        }
    }

    out.finish()
}

fn resolve_request(ctx: &ImportResolveCtx<'_>, import: &ImportRef) -> (ImportResolution, bool) {
    let type_only = import.mode == LookupMode::Type;
    let data = import.data::<TsImportData>().unwrap();
    let raw = import.specifier.as_str();
    let bindings = data.bindings.as_ref();
    let mut resolution = ImportResolution::default();
    let target = ts_relative_target(dir_of(ctx.from_file), raw);
    let file = if is_bare_ts_spec(raw) {
        let Some(file) = ctx.workspace(ctx.from_file, raw, type_only) else {
            // Outside the workspace the explicit source edge is the only evidence.
            if !type_only {
                resolution.add(
                    ImportDestination::External(ctx.index.external(raw.to_owned())),
                    None,
                );
            }
            return (resolution, type_only);
        };
        file
    } else {
        let Some(file) = target
            .as_deref()
            .and_then(|t| resolve_module(ctx.index, ctx.from_file, t, type_only))
        else {
            return (resolution, false);
        };
        file
    };
    // A direct import establishes a dependency even when no export binding is known.
    let direct = ctx
        .index
        .file_data(&file)
        .is_none_or(|module| module.reexports.is_empty());

    if direct && !type_only {
        resolution.add(ImportDestination::File(file), None);
        return (resolution, false);
    }

    let selections = match bindings {
        Some(TypeScriptBindings::Import(names)) => names
            .iter()
            .map(|name| {
                (
                    ExportSelection::Named(name),
                    data.type_only_names.contains(name),
                )
            })
            .collect(),
        Some(TypeScriptBindings::Reexport(exports)) => exports.sources_for(ExportSelection::All),
        None => vec![(ExportSelection::All, false)],
    };
    // Named imports through a directory entry point are attributed to their bindings.
    // Other imports and re-exports also depend on the targeted file itself.
    let retain_file = direct
        || ctx.index.files.contains_production(&file)
            && (!matches!(bindings, Some(TypeScriptBindings::Import(_)))
                || target
                    .as_deref()
                    .is_some_and(|t| Path::new(&file).parent() != Some(Path::new(t))));
    let (mut res, proven) = resolve_barrel(ctx, file.clone(), selections, retain_file, type_only);
    if target.is_none()
        && res.files.is_empty()
        && res.external.is_empty()
        && ctx.index.files.contains_production(&file)
    {
        res.add(ImportDestination::File(file), None);
    }
    (res, proven)
}

fn named_binding(node: Node<'_>, src: &[u8]) -> Option<Binding> {
    let name = node.child_by_field_name("name")?;
    let alias = node.child_by_field_name("alias").unwrap_or(name);
    Some(Binding {
        name: ts_export_name(alias, src)?,
        source: Some(ts_export_name(name, src)?),
        type_only: has_ts_keyword_child(node, src, "type"),
    })
}

fn ts_exports(node: Node<'_>, src: &[u8]) -> Option<TypeScriptExports> {
    for child in node.named_children(&mut node.walk()) {
        let names = match child.kind() {
            "export_clause" => child
                .named_children(&mut child.walk())
                .filter_map(|n| named_binding(n, src))
                .collect(),
            "namespace_export" => vec![Binding {
                name: ts_export_name(first_ts_child(child)?, src)?,
                source: None,
                type_only: false,
            }],
            _ => continue,
        };
        return Some(TypeScriptExports::Named(names));
    }
    None
}

fn ts_imports(node: Node<'_>, src: &[u8], mut named: Option<&mut Vec<String>>) -> Vec<Binding> {
    let mut imports = Vec::new();
    let Some(clause) = node
        .named_children(&mut node.walk())
        .find(|n| n.kind() == "import_clause")
    else {
        return imports;
    };
    let type_only = has_ts_keyword_child(node, src, "type");
    for child in clause.named_children(&mut clause.walk()) {
        let (local, source) = match child.kind() {
            "identifier" => (Some(child), Some("default".into())),
            "namespace_import" => (first_ts_child(child), None),
            "named_imports" => {
                for spec in child.named_children(&mut child.walk()) {
                    if let Some(mut binding) = named_binding(spec, src) {
                        binding.type_only |= type_only;
                        if let Some(names) = &mut named {
                            names.extend(binding.source.clone());
                        }
                        imports.push(binding);
                    }
                }
                continue;
            }
            _ => continue,
        };
        if let Some(name) = local.and_then(|n| ts_export_name(n, src)) {
            imports.push(Binding {
                name,
                source,
                type_only,
            });
        }
    }
    imports
}

fn ts_statement_is_type_only(node: Node<'_>, src: &[u8]) -> bool {
    if has_ts_keyword_child(node, src, "type") {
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

fn ts_export_name(node: Node<'_>, src: &[u8]) -> Option<String> {
    if node.kind() == "string" {
        ts_module_specifier(node, src)
    } else {
        Some(node.utf8_text(src).ok()?.to_owned())
    }
}

fn first_ts_child(node: Node<'_>) -> Option<Node<'_>> {
    node.named_children(&mut node.walk())
        .find(|child| !child.is_extra())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TypeScriptReexport {
    specifier: String,
    line: usize,
    exports: TypeScriptExports,
    type_only: bool,
}

type ImportBinding = (String, Option<String>, bool);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypeScriptModule {
    local_exports: BTreeMap<String, String>,
    type_declarations: BTreeSet<String>,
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
        let mut declarations = BTreeMap::new();
        for node in root.named_children(&mut cursor) {
            let declaration = node.child_by_field_name("declaration").unwrap_or(node);
            let is_type = matches!(
                declaration.kind(),
                "interface_declaration" | "type_alias_declaration"
            );
            // Merged declarations with a value side are runtime bindings.
            for name in ts_decl_names(declaration, src) {
                declarations
                    .entry(name)
                    .and_modify(|ty| *ty &= is_type)
                    .or_insert(is_type);
            }
            match node.kind() {
                "import_statement" => {
                    if let Some(spec) = ts_module_source(node, src) {
                        es_module = true;
                        let bindings = ts_imports(node, src, None);
                        for binding in &bindings {
                            let type_only = binding.type_only
                                && !bindings.iter().any(|v| {
                                    !v.type_only
                                        && v.source == binding.source
                                        && v.name == binding.name
                                });
                            imports.insert(
                                binding.name.clone(),
                                (spec.clone(), binding.source.clone(), type_only),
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
            type_declarations: declarations
                .into_iter()
                .filter(|(_, ty)| *ty)
                .map(|(name, _)| name.to_owned())
                .collect(),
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
                    .and_then(|value| value.utf8_text(src).ok())
                    .filter(|name| imports.contains_key(*name))
                    .or_else(|| ts_decl_names(node.child_by_field_name("declaration")?, src).next())
                    .map(str::to_owned);
                module.export_binding(
                    Binding {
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
        mut export: Binding,
        line: usize,
        imports: &BTreeMap<String, ImportBinding>,
    ) {
        if let Some((specifier, source, type_only)) =
            export.source.as_deref().and_then(|name| imports.get(name))
        {
            export.source.clone_from(source);
            export.type_only |= *type_only;
            self.reexports.push(TypeScriptReexport {
                specifier: specifier.clone(),
                line,
                exports: TypeScriptExports::Named(vec![export]),
                type_only: *type_only,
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
            let binding = match node.kind() {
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
                    continue;
                }
                "identifier" | "type_identifier" | "shorthand_property_identifier_pattern" => {
                    return node.utf8_text(src).ok();
                }
                "pair_pattern" => node.child_by_field_name("value"),
                "assignment_pattern" | "object_assignment_pattern" => {
                    node.child_by_field_name("left")
                }
                "required_parameter" | "optional_parameter" => node
                    .child_by_field_name("pattern")
                    .or_else(|| node.child_by_field_name("name")),
                "nested_identifier" | "member_expression" => node.child_by_field_name("object"),
                "import_alias" | "import_require_clause" => first_ts_child(node),
                _ => node.child_by_field_name("name"),
            };
            pending.extend(binding);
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
                    "variable_declaration" if shadows_require(node, src) => return true,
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

fn shadows_require(node: Node<'_>, src: &[u8]) -> bool {
    node.named_children(&mut node.walk()).any(|decl| {
        if !ts_binds_require(decl.child_by_field_name("name"), src) {
            return false;
        }
        let Some(value) = decl.child_by_field_name("value") else {
            return node.kind() != "variable_declaration";
        };
        !value
            .child_by_field_name("function")
            .and_then(|f| f.utf8_text(src).ok())
            .is_some_and(|f| f.rsplit('.').next() == Some("createRequire"))
    })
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
    scope.named_children(&mut scope.walk()).any(|stmt| {
        let declaration = match stmt.kind() {
            "export_statement" => stmt.child_by_field_name("declaration").unwrap_or(stmt),
            _ => stmt,
        };
        match declaration.kind() {
            "lexical_declaration" => shadows_require(declaration, src),
            "function_declaration"
            | "generator_function_declaration"
            | "class_declaration"
            | "abstract_class_declaration"
            | "enum_declaration"
            | "import_alias" => ts_binds_require(Some(declaration), src),
            "import_statement" => {
                ts_imports(declaration, src, None)
                    .iter()
                    .any(|binding| !binding.type_only && binding.name == "require")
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
    index: &Cx<'_>,
    from_file: &str,
    target: &str,
    type_only: bool,
) -> Option<String> {
    let raw = normalize_repo_path(target);
    let matches = |candidate: &str| {
        candidate != from_file
            && (index.files.contains_production(candidate) || index.has_slot_file(candidate))
    };
    let mut buf = String::with_capacity(raw.len() + 12);
    let extensions = TYPESCRIPT_META.extensions.iter().copied().chain(["d.ts"]);
    if raw.is_empty() {
        for ext in extensions {
            buf.clear();
            buf.push_str("index.");
            buf.push_str(ext);
            if matches(&buf) {
                return Some(buf);
            }
        }
        return None;
    }
    if let Some((stem, ext)) = raw.rsplit_once('.')
        && let Some((sources, declaration, scripts)) = ts_extension_map(ext)
    {
        let iter = sources
            .iter()
            .copied()
            .chain(type_only.then_some(declaration))
            .chain(scripts.iter().copied())
            .chain((!type_only).then_some(declaration));
        for cand_ext in iter {
            buf.clear();
            buf.push_str(stem);
            buf.push('.');
            buf.push_str(cand_ext);
            if matches(&buf) {
                return Some(buf);
            }
        }
        return None;
    }
    if matches(&raw) {
        return Some(raw.into_owned());
    }
    for ext in extensions.clone() {
        buf.clear();
        buf.push_str(&raw);
        buf.push('.');
        buf.push_str(ext);
        if matches(&buf) {
            return Some(buf);
        }
    }
    for ext in extensions {
        buf.clear();
        buf.push_str(&raw);
        buf.push_str("/index.");
        buf.push_str(ext);
        if matches(&buf) {
            return Some(buf);
        }
    }
    None
}

fn ts_extension_map(
    ext: &str,
) -> Option<(
    &'static [&'static str],
    &'static str,
    &'static [&'static str],
)> {
    Some(match ext {
        "js" => (&["ts", "tsx"], "d.ts", &["js", "jsx"]),
        "jsx" => (&["tsx", "ts"], "d.ts", &["jsx", "js"]),
        "mjs" => (&["mts"], "d.mts", &["mjs"]),
        "cjs" => (&["cts"], "d.cts", &["cjs"]),
        "ts" => (&["ts"], "d.ts", &[]),
        "tsx" => (&["tsx"], "d.ts", &[]),
        "mts" => (&["mts"], "d.mts", &[]),
        "cts" => (&["cts"], "d.cts", &[]),
        _ => return None,
    })
}

fn type_target(index: &Cx<'_>, (destination, binding): &ExportOrigin) -> bool {
    let ImportDestination::File(file) = destination else {
        return false;
    };
    let Some(module) = index.file_data(file).filter(|m| m.parsed) else {
        return false;
    };
    if TS_DECLARATION_SUFFIXES
        .iter()
        .any(|suffix| file.ends_with(suffix))
    {
        return true;
    }
    match binding {
        Some(name) => module.type_declarations.contains(name),
        None => {
            !module.local_exports.is_empty()
                && module
                    .local_exports
                    .values()
                    .all(|name| module.type_declarations.contains(name))
        }
    }
}

fn resolve_barrel(
    ctx: &ImportResolveCtx<'_>,
    file: String,
    selections: Vec<(ExportSelection<'_>, bool)>,
    retain_file: bool,
    type_only: bool,
) -> (ImportResolution, bool) {
    let mut resolver = BarrelResolver {
        ctx,
        type_request: type_only,
        active: BTreeSet::new(),
        cache: BTreeMap::new(),
        cycle_cuts: 0,
    };
    let mut proven = type_only && !selections.is_empty();
    let mut resolved = BTreeMap::new();
    for (selection, binding_type_only) in selections {
        // Forwarding can change lookup mode, never the original request's runtime status.
        resolver.type_request = type_only || binding_type_only;
        if let Some(targets) = resolver.resolve(file.clone(), selection, resolver.type_request) {
            proven = proven
                && !targets.is_empty()
                && targets.keys().all(|origin| type_target(ctx.index, origin));
            merge_export_targets(&mut resolved, targets, false);
        } else {
            proven = false;
        }
    }
    if retain_file {
        resolved.retain(|(destination, _), _| !matches!(destination, ImportDestination::File(path) if path == &file));
        resolved.insert((ImportDestination::File(file), None), (0, None));
    }
    let mut resolution = ImportResolution::default();
    for ((destination, _), (_, hop)) in resolved {
        resolution.add(destination, hop);
    }
    (resolution, proven)
}

// Keep the shortest path to each origin, with ties in source order.
// Named exports carry a local binding so star branches can distinguish aliases within a file.
type ExportOrigin = (ImportDestination, Option<String>);
type ExportTargets = BTreeMap<ExportOrigin, (usize, Option<(String, usize)>)>;
type ExportKey<'a> = (String, ExportSelection<'a>, bool, bool);

struct BarrelResolver<'a> {
    ctx: &'a ImportResolveCtx<'a>,
    type_request: bool,
    active: BTreeSet<ExportKey<'a>>,
    cache: BTreeMap<ExportKey<'a>, Option<ExportTargets>>,
    cycle_cuts: usize,
}

impl<'a> BarrelResolver<'a> {
    /// An empty set means no export was found. `None` means the binding is ambiguous.
    fn resolve(
        &mut self,
        file: String,
        selection: ExportSelection<'a>,
        type_only: bool,
    ) -> Option<ExportTargets> {
        let ctx = self.ctx;
        if file == ctx.from_file {
            return Some(BTreeMap::new());
        }
        let Some(module) = ctx.index.file_data(&file) else {
            return Some(BTreeMap::from([(
                (
                    ImportDestination::File(file),
                    selection.binding_name().map(str::to_owned),
                ),
                (0, None),
            )]));
        };
        let key = (file, selection, type_only, self.type_request);
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        if !self.active.insert(key.clone()) {
            self.cycle_cuts += 1;
            return Some(BTreeMap::new());
        }
        let cycle_cuts = self.cycle_cuts;
        let result = self.resolve_routes(&key.0, module, selection, type_only);
        self.active.remove(&key);
        // A path pruned by an ancestor may be usable from a different branch.
        if self.cycle_cuts == cycle_cuts && matches!(selection, ExportSelection::Named(_)) {
            self.cache.insert(key, result.clone());
        }
        result
    }

    fn resolve_routes(
        &mut self,
        barrel: &str,
        module: &'a TypeScriptModule,
        selection: ExportSelection<'a>,
        type_only: bool,
    ) -> Option<ExportTargets> {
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
                let bare = is_bare_ts_spec(specifier);
                let target = if bare {
                    self.ctx.workspace(barrel, specifier, route_type_only)
                } else {
                    ts_relative_target(dir_of(barrel), specifier).and_then(|spec| {
                        resolve_module(self.ctx.index, barrel, &spec, route_type_only)
                    })
                };
                let mut targets = match target {
                    Some(file) => match self.resolve(file, source, route_type_only) {
                        Some(targets) => targets,
                        None if named => return None,
                        None => continue,
                    },
                    None if bare && !self.type_request => {
                        let dest =
                            ImportDestination::External(self.ctx.index.external(specifier.clone()));
                        BTreeMap::from([(
                            (dest, source.binding_name().map(str::to_owned)),
                            (0, None),
                        )])
                    }
                    None => continue,
                };
                if named && star && conflicting_workspace_exports(&resolved, &targets) {
                    return None;
                }
                for (depth, hop) in targets.values_mut() {
                    *depth += 1;
                    *hop = Some((barrel.to_owned(), route.line));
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
        if (local && (resolved.is_empty() || self.ctx.index.files.contains_production(barrel)))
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

fn conflicting_workspace_exports(left: &ExportTargets, right: &ExportTargets) -> bool {
    // External star exports are candidates because their exported names aren't indexed.
    let workspace = |(target, _): &&ExportOrigin| matches!(target, ImportDestination::File(_));
    let mut left = left.keys().filter(workspace).peekable();
    let mut right = right.keys().filter(workspace).peekable();
    left.peek().is_some() && right.peek().is_some() && left.ne(right)
}

fn merge_export_targets(resolved: &mut ExportTargets, targets: ExportTargets, keep_bindings: bool) {
    for ((file, binding), target) in targets {
        let origin = (file, if keep_bindings { binding } else { None });
        resolved
            .entry(origin)
            .and_modify(|entry| {
                if target.0 < entry.0 {
                    *entry = target.clone();
                }
            })
            .or_insert(target);
    }
}

/// Candidate repo-relative file paths for a normalized TypeScript import target,
/// in type-resolution precedence order. Explicit extensions use companion files before JavaScript.
/// Other targets try the exact path, then file candidates before directory indexes.
///
/// An empty normalized path targets a repository root index file.
#[must_use]
pub(crate) fn ts_import_candidates(ts_path: &str) -> Vec<String> {
    ts_request_candidates(ts_path, true)
}

fn ts_request_candidates(ts_path: &str, type_only: bool) -> Vec<String> {
    let raw = normalize_repo_path(ts_path);
    let extensions = TYPESCRIPT_META.extensions.iter().copied().chain(["d.ts"]);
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

fn ts_module(path: &Path) -> String {
    let mut parts = path_module_parts(path, TYPESCRIPT_META.extensions);
    let stem = parts.pop().unwrap_or_default();
    if parts.is_empty() || stem != "index" {
        parts.push(stem);
    }
    parts.join("::")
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

    for child in node.named_children(&mut node.walk()) {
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
        let (kind, body) =
            if let Some(value) = val.and_then(|v| ts_callable_initializer(v, src, functions)) {
                functions.insert(name.to_owned());
                (DeclKind::Function, value.child_by_field_name("body"))
            } else if is_const {
                (DeclKind::Const, None)
            } else {
                (DeclKind::Static, None)
            };
        out.push_decl(
            DeclSpec::new(child, kind, name)
                .public(exported)
                .signature(node_header_before(child, src, body)),
        );
    }
}

fn class_member<'a>(
    member: Node<'a>,
    name_node: Option<Node<'a>>,
    src: &'a [u8],
    method: bool,
) -> Option<DeclSpec<'a>> {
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
    let (kind, body) = if method {
        if name == "constructor" {
            return None;
        }
        (DeclKind::Method, member.child_by_field_name("body"))
    } else if let Some(value) = member
        .child_by_field_name("value")
        .and_then(|v| ts_effect_or_function(v, src))
    {
        (DeclKind::Method, value.child_by_field_name("body"))
    } else {
        (DeclKind::Static, None)
    };
    let prefix = if method && has_ts_keyword_child(member, src, "set") {
        "set_"
    } else {
        ""
    };
    Some(
        DeclSpec::new(member, kind, name)
            .qualified(format!("{class_name}::{prefix}{name}"))
            .public(exported && !private)
            .signature(node_header_before(member, src, body)),
    )
}

fn has_ts_keyword_child(node: Node<'_>, src: &[u8], kw: &str) -> bool {
    node.children(&mut node.walk())
        .any(|c| !c.is_named() && c.utf8_text(src) == Ok(kw))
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
    if let Some(body) = ts_effect_or_function(node, src) {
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

fn ts_effect_or_function<'a>(node: Node<'a>, src: &[u8]) -> Option<Node<'a>> {
    if is_ts_fn_expr(node) {
        return Some(node);
    }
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
    call_fn: Node<'_>,
    test_name: Node<'_>,
    out: &mut SpanBuilder<'_>,
) {
    let src = out.source();
    if !ts_member_chain(call_fn, src).is_some_and(|chain| is_ts_test_callee(&chain)) {
        return;
    }
    let leaf = slugify_ts_test_name(strip_quotes(test_name.utf8_text(src).unwrap()));
    if leaf.is_empty() {
        return;
    }

    // Collect enclosing `describe("...")` and `@effect/vitest` `layer(...)("...")` blocks
    // so nested suites get unique qualified test slugs.
    let mut suites = Vec::new();
    for anc in ael_ast::query::ancestors(call) {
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
    }
    suites.reverse();
    let qualified = ael_ast::query::qualify(&suites.join("::"), &leaf);
    out.push_decl(
        DeclSpec::new(call, DeclKind::Function, &leaf)
            .qualified(qualified)
            .test(true),
    );
}

fn slugify_ts_test_name(raw: &str) -> String {
    raw.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("_")
        .to_ascii_lowercase()
}

pub(crate) const TS_DECLARATION_SUFFIXES: &[&str] = &[".d.ts", ".d.mts", ".d.cts"];

#[derive(Debug)]
struct TsImportData {
    key: String,
    normalized: Option<RepoPath>,
    bindings: Option<TypeScriptBindings>,
    type_only_names: Vec<String>,
}

impl ImportData for TsImportData {
    fn sort_key(&self) -> &str {
        &self.key
    }

    fn probe_candidates(&self) -> Vec<String> {
        self.normalized
            .as_ref()
            .map_or_else(Vec::new, |p| ts_import_candidates(p))
    }

    fn mentions(&self, name: &str) -> Option<ImportMention> {
        let matches = match self.bindings.as_ref()? {
            TypeScriptBindings::Import(names) if !names.iter().any(|n| n == "*") => {
                names.iter().any(|n| n == name)
            }
            TypeScriptBindings::Reexport(TypeScriptExports::Named(names))
                if names.iter().all(|n| n.source.is_some()) =>
            {
                names.iter().any(|n| n.source.as_deref() == Some(name))
            }
            _ => return None,
        };
        Some(ImportMention {
            matches,
            precise: true,
        })
    }
}

type Cx<'a> = core::ResolveCx<'a, TypeScriptLang>;
#[derive(Clone, Default)]
pub struct NodeState {
    ts_resolver: OnceLock<Arc<TsWorkspaceResolver>>,
}

trait TsCxExt {
    fn external(&self, spec: String) -> ExternalImport;
    fn file_is_esm_package(&self, file: &str) -> bool;
}

impl TsCxExt for Cx<'_> {
    fn external(&self, spec: String) -> ExternalImport {
        core::ExternalImport::new(TYPESCRIPT_META.id, spec, |ext, name| {
            slash_prefix_matches(ext.specifier(), name)
        })
    }

    fn file_is_esm_package(&self, file: &str) -> bool {
        core::nearest_in_dir(
            &self.models.get::<NpmModel>().data.ts_package_manifests,
            file,
        )
        .is_some_and(|(_, manifest)| manifest.is_esm)
    }
}

fn hash_contract_tokens(root: Node<'_>, src: &[u8]) -> String {
    let mut hasher = blake3::Hasher::new();
    if matches!(
        root.kind(),
        "interface_declaration" | "type_alias_declaration"
    ) && let Some(export) = root.parent().filter(|n| n.kind() == "export_statement")
    {
        for token in export
            .children(&mut export.walk())
            .filter(|n| matches!(n.kind(), "export" | "default"))
        {
            hash_token(&mut hasher, token.kind().as_bytes());
        }
    }
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        let kind = node.kind();
        if node.child_count() == 0 || kind == "string" {
            hash_token(&mut hasher, &src[node.byte_range()]);
        } else {
            let mut cursor = node.walk();
            let children: Vec<_> = node
                .children(&mut cursor)
                .filter(|child| child.kind() != "comment")
                .collect();
            for (i, child) in children.iter().enumerate().rev() {
                let cosmetic = match (kind, child.kind()) {
                    ("interface_body" | "object_type", ";" | ",")
                    | ("type_alias_declaration", ";") => true,
                    ("union_type", "|") | ("intersection_type", "&") => i == 0,
                    (
                        "type_parameters" | "type_arguments" | "formal_parameters" | "tuple_type",
                        ",",
                    ) => children
                        .get(i + 1)
                        .is_none_or(|next| matches!(next.kind(), ")" | "]" | ">")),
                    _ => false,
                };
                if !cosmetic {
                    stack.push(*child);
                }
            }
        }
    }
    hasher.finalize().to_hex().to_string()
}

pub fn register(b: &mut RegistryBuilder) {
    shared_npm::register(b);
    b.language(TypeScriptLang);
}

static TYPESCRIPT_META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions {
        test_globs: &[
            "**/*.test.{ts,tsx,mts,cts,js,jsx,mjs,cjs}",
            "**/*.spec.{ts,tsx,mts,cts,js,jsx,mjs,cjs}",
            "**/__tests__/**",
        ],
        auto_ignore_file_suffixes: TS_DECLARATION_SUFFIXES,
        auto_ignore_tool_configs: &[
            ("typescript", "vite.config"),
            ("typescript", "vitest.config"),
            ("typescript", "eslint.config"),
            ("typescript", ".eslintrc"),
        ],
        ..CoreLanguageConventions::EMPTY
    },
    id: core::LanguageId::new("typescript"),
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "TypeScript",
    code_fence_tag: "ts",
    extensions: &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"],
    dir_entry_suffixes: &["/index.ts", "/index.tsx"],
    accepts_dot_anchor_separator: true,
    accepts_source_roots: false,
    label_comment_forms: &["// @ael-label <tag>", "/* @ael-label <tag> */"],
    notes: &[
        "Imports follow re-exports through barrels such as `index.ts`.",
        "A setter anchors as `Class::set_prop`.",
        "`test`, `it` and `Deno.test` blocks are test symbols that `verified_by` can bind. The name is the title in lowercase with `_` between words, after each enclosing `describe` title: `ledger::posts_entries`.",
    ],
    capabilities: LanguageCapabilities {
        symbol_level_imports: true,
        has_transitive_includes: false,
        flat_namespace: false,
        precedent_requires_all_names: false,
    },
    maturity: LanguageMaturity::Stable,
};

impl core::Language for TypeScriptLang {
    fn meta(&self) -> &'static LanguageMeta {
        &TYPESCRIPT_META
    }

    fn watches_provider(&self, _: Option<core::LanguageId>) -> bool {
        true
    }

    fn models(&self) -> &'static [ProjectModelId] {
        &[NPM_MODEL_ID]
    }

    type State = NodeState;
    type FileData = TypeScriptModule;
    fn syntax(&self) -> &'static SyntaxRules {
        &SyntaxRules {
            signature_mode: |kind| match kind {
                DeclKind::Interface => SignatureMode::Contract,
                DeclKind::TypeAlias => SignatureMode::TypeExpr,
                _ => SignatureMode::Header,
            },
            hash_contract: Some(hash_contract_tokens),
            ..SyntaxRules::DEFAULT
        }
    }

    fn parse(&self, file: &RepoPath, bytes: &[u8]) -> core::ParsedFile<Self::FileData> {
        let (lang, kinds) = if is_tsx(Path::new(file.as_str())) {
            (LANGUAGE_TSX, &*TSX_KINDS)
        } else {
            (LANGUAGE_TYPESCRIPT, &*TS_KINDS)
        };
        core::lower_tree(
            file,
            bytes,
            &TYPESCRIPT_META,
            &lang.into(),
            self.syntax(),
            Default::default,
            |path, source, tree, flags| {
                if TS_DECLARATION_SUFFIXES
                    .iter()
                    .any(|suffix| file.as_str().ends_with(suffix))
                {
                    flags.insert(ael_ast::resolve::FileFlags::DECLARATION);
                }
                let spans = extract_symbols(path, source, tree, kinds);
                (
                    spans,
                    TypeScriptModule::extract(tree.root_node(), file, source.as_bytes()),
                )
            },
        )
    }

    fn insert(&self, state: &mut NodeState, _: &RepoPath, _: Tier, _: &TypeScriptModule) {
        state.ts_resolver.take();
    }

    fn remove(&self, state: &mut NodeState, _: &RepoPath, _: Tier, _: &TypeScriptModule) {
        state.ts_resolver.take();
    }

    fn probe_candidates(&self, cx: &core::ResolveCx<'_, Self>, span: &SymbolSpan) -> Vec<String> {
        let Some(normalized) = span
            .import_ref()
            .and_then(|r| r.data::<TsImportData>())
            .and_then(|d| d.normalized.as_ref())
        else {
            return Vec::new();
        };
        let resolution = self.resolve(cx, span).resolution;
        if resolution.files.is_empty() && resolution.external.is_empty() {
            ts_import_candidates(normalized)
        } else {
            Vec::new()
        }
    }

    fn production_files_changed(&self, state: &mut NodeState) {
        state.ts_resolver.take();
    }

    fn invalidate_models(&self, state: &mut NodeState) {
        state.ts_resolver.take();
    }

    fn resolve(&self, cx: &core::ResolveCx<'_, Self>, span: &SymbolSpan) -> ResolutionOutcome {
        let request = ImportResolveCtx::new(cx, span);
        let (mut result, _) = resolve_request(&request, span.import_ref().unwrap());
        let mut issue = request.issue.take();
        if !result.external.is_empty() {
            let npm = cx.models.get::<NpmModel>();
            if npm.issues.iter().any(|issue| {
                let (dir, name) = shared_npm::manifest_parts(&issue.path);
                dir.is_empty()
                    || enclosing_dirs(&span.file).any(|parent| parent == dir)
                    || (name == "package.json"
                        && npm.data.workspace_dirs().any(|member| member == dir))
            }) {
                issue.get_or_insert(ResolutionIssue::Unresolved { hint: None });
            }
        }
        if issue.is_some() {
            result.external.clear();
        }
        ResolutionOutcome {
            resolution: result,
            issues: issue.into_iter().collect(),
        }
    }

    fn import_type_only_origin(
        &self,
        cx: &core::ResolveCx<'_, Self>,
        span: &SymbolSpan,
    ) -> TypeOnlyOrigin {
        let import = span.import_ref().unwrap();
        if import.flags.contains(ImportFlags::EXPLICIT_TYPE_DECL)
            && resolve_request(&ImportResolveCtx::new(cx, span), import).1
        {
            TypeOnlyOrigin::ExplicitTypeDeclaration
        } else {
            TypeOnlyOrigin::Ordinary
        }
    }
}
