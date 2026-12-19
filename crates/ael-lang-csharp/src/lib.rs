//! C# namespace, type and member declarations and explicit using directives.

use ael_ast::RepoPath;
use ael_ast::core::{self, CoreLanguageConventions, LanguageMeta};
use ael_ast::resolve::{ResolutionOutcome, Tier};
use std::path::Path;
use std::sync::LazyLock;

use tree_sitter::{Node, Query, QueryCursor, StreamingIterator, Tree};

use ael_ast::model::{
    DeclKind, ImportDestination, ImportRef, ImportResolution, LanguageCapabilities,
    LanguageMaturity, SymbolSpan,
};
use ael_ast::query::{
    DeclSpec, SpanBuilder, Visibility, ancestors, child_name_text, compile_query,
    declarator_signature, has_child_text, node_header_before, path_is_test_or_bench,
    path_module_parts, qualify,
};

pub const ID: core::LanguageId = core::LanguageId::new("csharp");
pub static META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions::EMPTY,
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "C#",
    code_fence_tag: "csharp",
    extensions: &["cs"],
    dir_entry_suffixes: &[],
    accepts_dot_anchor_separator: true,
    accepts_source_roots: false,
    label_comment_forms: &["// @ael-label <tag>", "/* @ael-label <tag> */"],
    notes: &[
        "Experimental. Add `experimental = [\"lang:csharp\"]` under `[ael]` in `.ael/kcl.mod` to enable C#.",
        "Explicit `using` directives, including aliases and static imports, follow declared namespaces and types. Duplicate providers can produce multiple targets.",
    ],
    capabilities: LanguageCapabilities {
        symbol_level_imports: false,
        has_transitive_includes: false,
        flat_namespace: false,
        precedent_requires_all_names: false,
    },
    maturity: LanguageMaturity::Experimental,
};

pub fn register(b: &mut ael_ast::core::RegistryBuilder) {
    b.language(CSharpLang);
}

const SYMBOLS: &str = include_str!("symbols.scm");
static QUERY: LazyLock<Query> =
    LazyLock::new(|| compile_query(&tree_sitter_c_sharp::LANGUAGE.into(), SYMBOLS));

/// Tree-sitter language adapter for C# compilation units.
#[derive(Debug, Default, Clone, Copy)]
pub struct CSharpLang;

fn namespace_files<'a>(
    cx: &'a core::ResolveCx<'_, CSharpLang>,
    import: &ImportRef,
) -> &'a [String] {
    let path = import.specifier.as_str();
    let mut namespace = import
        .data::<Using>()
        .unwrap()
        .enclosing
        .as_deref()
        .unwrap_or_default();
    while !namespace.is_empty() {
        let files = cx.state.resolve(&qualify(namespace, path));
        if !files.is_empty() {
            return files;
        }
        namespace = namespace.rsplit_once("::").map_or("", |(outer, _)| outer);
    }
    cx.state.resolve(&path.to_owned())
}

fn extract(path: &Path, source: &str, tree: &Tree) -> (Vec<SymbolSpan>, Vec<String>) {
    let src = source.as_bytes();
    let mut out = SpanBuilder::new(
        &core::SyntaxRules::DEFAULT,
        path,
        path_module_parts(path, META.extensions).join("::"),
        source,
    );
    let mut providers = Vec::new();
    let mut file_namespace = String::new();
    let test_file = path_is_test_or_bench(path);
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&QUERY, tree.root_node(), src);
    while let Some(m) = matches.next() {
        let item = m.captures()[0];
        let node = item.node;
        let tag = QUERY.capture_names()[item.index as usize];
        let scope = Scope::of(node, source, &file_namespace);
        if tag == "using" {
            // The optional name field is the alias. Only the right-hand type or namespace routes.
            if let Some(target) = node
                .named_children(&mut node.walk())
                .filter(|n| !n.is_extra())
                .last()
            {
                let mut pending = vec![target];
                while let Some(ty) = pending.pop() {
                    if (ty == target
                        || ty
                            .parent()
                            .is_some_and(|p| p.kind() == "type_argument_list"))
                        && let Some(target) = canonical_path(ty, source)
                    {
                        let import = ImportRef::simple(ID, target.path.as_str()).with_data(Using {
                            enclosing: (!target.is_global).then(|| scope.namespace.clone()),
                        });
                        out.push_import(node, target.path, import);
                    }
                    pending.extend(ty.named_children(&mut ty.walk()));
                }
            }
            continue;
        }
        if tag == "namespace" {
            if let Some(local) = namespace_name(node, source) {
                let full = qualify(&scope.namespace, &local.path);
                if node.kind() == "file_scoped_namespace_declaration" {
                    file_namespace.clone_from(&full);
                }
                let leaf = local.path.rsplit("::").next().unwrap();
                out.push_module(node, scope.namespace, leaf, full.clone(), true);
                providers.push(full);
            }
            continue;
        }
        let kind = match tag {
            "class" => DeclKind::Class,
            "struct" => DeclKind::Struct,
            "interface" => DeclKind::Interface,
            "enum" => DeclKind::Enum,
            "record" if has_child_text(node, src, "struct", |_| true) => DeclKind::Struct,
            "record" => DeclKind::Class,
            "delegate" => DeclKind::TypeAlias,
            "method" => DeclKind::Method,
            "field" if has_child_text(node, src, "modifier", |m| m == "const") => DeclKind::Const,
            "field" if has_child_text(node, src, "modifier", |m| m == "static") => DeclKind::Static,
            "field" => continue,
            _ => unreachable!("bundled C# query"),
        };
        let (name, signature) = if tag == "field" {
            let ident = m.captures()[1].node;
            let declarator = ident.parent().unwrap();
            let variables = declarator.parent().unwrap();
            let first = variables
                .named_children(&mut variables.walk())
                .find(|n| n.kind() == "variable_declarator")
                .unwrap();
            (
                &source[ident.byte_range()],
                Some(declarator_signature(source, node, first, declarator)),
            )
        } else {
            let Some(name) = child_name_text(node, source) else {
                continue;
            };
            (
                name,
                node_header_before(node, src, node.child_by_field_name("body")),
            )
        };
        let name = name.trim_start_matches('@');
        let qualified = qualify(&scope.types, name);
        if kind.is_type() {
            providers.push(qualify(&scope.namespace, &qualified));
        }
        let test = kind == DeclKind::Method
            && ((test_file && name.starts_with("Test")) || has_test_attribute(node, source));
        let mut decl = DeclSpec::new(node, kind, name)
            .qualified(qualified)
            .public(scope.visibility == Visibility::Public)
            .restricted(scope.visibility == Visibility::Restricted)
            .test(test)
            .signature(signature);
        if !scope.namespace.is_empty() {
            decl = decl.module_path(scope.namespace);
        }
        out.push_decl(decl);
    }
    (out.finish(), providers)
}

struct QualifiedPath {
    path: String,
    is_global: bool,
}

fn namespace_name(node: Node<'_>, source: &str) -> Option<QualifiedPath> {
    canonical_path(node.child_by_field_name("name")?, source)
}

fn canonical_path(mut node: Node<'_>, source: &str) -> Option<QualifiedPath> {
    let mut parts = Vec::new();
    let mut is_global = false;
    loop {
        let leaf = match node.kind() {
            "qualified_name" | "alias_qualified_name" => node.child_by_field_name("name")?,
            _ => node,
        };
        let ident = match leaf.kind() {
            "generic_name" => leaf
                .named_children(&mut leaf.walk())
                .find(|n| n.kind() == "identifier")?,
            "identifier" => leaf,
            _ => return None,
        };
        if ident.is_missing() {
            return None;
        }
        parts.push(source[ident.byte_range()].trim_start_matches('@'));
        match node.kind() {
            "qualified_name" => node = node.child_by_field_name("qualifier")?,
            "alias_qualified_name" => {
                let alias = node.child_by_field_name("alias")?;
                if &source[alias.byte_range()] != "global" {
                    return None;
                }
                is_global = true;
                break;
            }
            _ => break,
        }
    }
    parts.reverse();
    Some(QualifiedPath {
        path: parts.join("::"),
        is_global,
    })
}

struct Scope {
    namespace: String,
    types: String,
    visibility: Visibility,
}

impl Scope {
    fn of(node: Node<'_>, source: &str, file_namespace: &str) -> Self {
        let mut namespaces = Vec::new();
        let mut types = Vec::new();
        let mut visibility = access(node, source);
        for owner in ancestors(node) {
            match owner.kind() {
                "namespace_declaration" => {
                    namespaces.extend(namespace_name(owner, source).map(|ns| ns.path))
                }
                "class_declaration"
                | "struct_declaration"
                | "record_declaration"
                | "enum_declaration"
                | "interface_declaration" => {
                    types.extend(child_name_text(owner, source));
                    visibility = visibility.min(access(owner, source));
                }
                _ => {}
            }
        }
        if !file_namespace.is_empty() {
            namespaces.push(file_namespace.to_owned());
        }
        namespaces.reverse();
        types.reverse();
        Self {
            namespace: namespaces.join("::"),
            types: types.join("::"),
            visibility,
        }
    }
}

fn access(node: Node<'_>, source: &str) -> Visibility {
    let owner = node.parent().and_then(|n| n.parent());
    let mut visibility = match owner.map(|n| n.kind()) {
        Some("interface_declaration") => Visibility::Public,
        Some("class_declaration" | "struct_declaration" | "record_declaration") => {
            Visibility::Private
        }
        _ => Visibility::Restricted,
    };
    for modifier in node
        .named_children(&mut node.walk())
        .filter(|n| n.kind() == "modifier")
    {
        match &source[modifier.byte_range()] {
            "public" => return Visibility::Public,
            "private" | "file" => return Visibility::Private,
            "internal" | "protected" => visibility = Visibility::Restricted,
            _ => {}
        }
    }
    visibility
}

fn has_test_attribute(node: Node<'_>, source: &str) -> bool {
    node.named_children(&mut node.walk())
        .filter(|n| n.kind() == "attribute_list")
        .any(|list| {
            list.named_children(&mut list.walk())
                .filter_map(|attr| attr.child_by_field_name("name"))
                .any(|name| {
                    let leaf = source[name.byte_range()].rsplit('.').next().unwrap();
                    matches!(
                        leaf.strip_suffix("Attribute").unwrap_or(leaf),
                        "Fact" | "Theory" | "Test" | "TestMethod" | "TestCase"
                    )
                })
        })
}

#[derive(Debug)]
struct Using {
    enclosing: Option<String>,
}

impl core::ImportData for Using {
    fn sort_key(&self) -> &str {
        self.enclosing.as_deref().unwrap_or("global::")
    }
}

impl core::Language for CSharpLang {
    type FileData = Vec<String>;
    type State = core::ImportProviders<String>;

    fn meta(&self) -> &'static LanguageMeta {
        &META
    }

    fn parse(&self, file: &RepoPath, bytes: &[u8]) -> core::ParsedFile<Self::FileData> {
        core::lower_tree(
            file,
            bytes,
            &META,
            &tree_sitter_c_sharp::LANGUAGE.into(),
            self.syntax(),
            Default::default,
            |path, source, tree, _| extract(path, source, tree),
        )
    }

    fn resolve(
        &self,
        cx: &core::ResolveCx<'_, Self>,
        _span: &SymbolSpan,
        import: &ImportRef,
    ) -> ResolutionOutcome {
        let files = namespace_files(cx, import);
        let mut result = ImportResolution::default();
        if files.is_empty() {
            let external = core::ExternalImport::new(ID, import.specifier.clone(), |ext, name| {
                let mut parts = ext.specifier.split("::");
                name.split("::")
                    .flat_map(|part| part.split('.'))
                    .all(|part| parts.next() == Some(part))
            });
            result.add(ImportDestination::External(external), None);
        }
        for file in files {
            result.add(ImportDestination::File(file.clone()), None);
        }
        result.into()
    }

    fn recheck_direct_callers_on_provider_edit(&self) -> bool {
        true
    }

    fn insert(&self, state: &mut Self::State, file: &RepoPath, _: Tier, data: &Self::FileData) {
        state.insert(file, data.clone());
    }

    fn remove(&self, state: &mut Self::State, file: &RepoPath, _: Tier, _: &Self::FileData) {
        state.remove(file);
    }
}
