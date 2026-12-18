//! Java declarations and explicit imports, independent of source-root layout.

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
    DeclSpec, SpanBuilder, Visibility, child_name_text, compile_query, node_header_before, qualify,
};
use std::collections::BTreeSet;

pub const ID: core::LanguageId = core::LanguageId::new("java");
pub static META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions {
        test_globs: &["**/src/test/**", "**/*Test.java", "**/*Tests.java"],
        ..CoreLanguageConventions::EMPTY
    },
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "Java",
    code_fence_tag: "java",
    extensions: &["java"],
    dir_entry_suffixes: &[],
    accepts_dot_anchor_separator: true,
    accepts_source_roots: false,
    label_comment_forms: &["// @ael-label <tag>", "/* @ael-label <tag> */"],
    notes: &[
        "Experimental. Add `experimental = [\"lang:java\"]` under `[ael]` in `.ael/kcl.mod` to enable Java.",
        "Anchor methods through their declared package and enclosing types, such as `app.Service.calculate`. Overloads with the same name are ambiguous.",
        "Explicit imports, including static and wildcard imports, follow declared packages and types. Production imports exclude `src/test/`. Without a build classpath, duplicate providers can produce multiple targets.",
        "AEL does not infer implicit same-package references, fully qualified expressions or generated members.",
    ],
    capabilities: LanguageCapabilities {
        symbol_level_imports: true,
        has_transitive_includes: false,
        flat_namespace: false,
        precedent_requires_all_names: false,
    },
    maturity: LanguageMaturity::Experimental,
};

pub fn register(b: &mut ael_ast::core::RegistryBuilder) {
    b.language(JavaLang);
}

const SYMBOLS: &str = include_str!("symbols.scm");
static QUERY: LazyLock<Query> =
    LazyLock::new(|| compile_query(&tree_sitter_java::LANGUAGE.into(), SYMBOLS));

/// Tree-sitter language adapter for Java compilation units.
#[derive(Debug, Default, Clone, Copy)]
pub struct JavaLang;

fn extract(path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
    let root = tree.root_node();
    let package = root
        .named_children(&mut root.walk())
        .find(|n| n.kind() == "package_declaration")
        .and_then(|n| dotted_name(n, source))
        .unwrap_or_default();
    let mut out = SpanBuilder::new(
        ael_ast::core::Language::syntax(&JavaLang),
        path,
        canonical(&package),
        source,
    );
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&QUERY, root, source.as_bytes());
    while let Some(m) = matches.next() {
        let capture = m.captures()[0];
        let node = capture.node;
        let kind = match QUERY.capture_names()[capture.index as usize] {
            "import" => {
                if let Some(mut path) = dotted_name(node, source) {
                    if has_child(node, "asterisk") {
                        path.push_str(".*");
                    }
                    let mut import = ImportRef::simple(ID, path.as_str());
                    if let Some((owner, name)) = path.rsplit_once('.')
                        && name != "*"
                    {
                        import = import
                            .with_named_module(owner)
                            .with_flags(core::ImportFlags::PRECISE_MENTION)
                            .with_named_symbols([name]);
                    }
                    out.push_import(
                        node,
                        path,
                        import.with_data(JavaImport {
                            is_static: has_child(node, "static"),
                        }),
                    );
                }
                continue;
            }
            "class" => DeclKind::Class,
            "interface" => DeclKind::Interface,
            "enum" => DeclKind::Enum,
            "method" => DeclKind::Method,
            "field"
                if node.kind() == "constant_declaration"
                    || (modifier(node, "static") && modifier(node, "final")) =>
            {
                DeclKind::Const
            }
            "field" => continue,
            _ => unreachable!("bundled Java query"),
        };
        let Some((prefix, visibility)) = enclosing_types(node, source) else {
            continue;
        };
        let mut declare = |item, name: &str, signature| {
            out.push_decl(
                DeclSpec::new(item, kind, name)
                    .qualified(qualify(&prefix, name))
                    .public(visibility == Visibility::Public)
                    .restricted(visibility == Visibility::Restricted)
                    .signature(signature),
            );
        };
        let header =
            |field| node_header_before(node, source.as_bytes(), node.child_by_field_name(field));
        if kind == DeclKind::Const {
            let header = header("declarator");
            for field in node.children_by_field_name("declarator", &mut node.walk()) {
                if let Some(name) = child_name_text(field, source) {
                    let signature = header.as_ref().map(|h| format!("{h} {name}"));
                    declare(field, name, signature);
                }
            }
        } else if let Some(name) = child_name_text(node, source) {
            declare(node, name, header("body"));
        }
    }
    out.finish()
}

fn canonical(name: &str) -> String {
    name.replace('.', "::")
}

fn has_child(node: Node<'_>, kind: &str) -> bool {
    node.children(&mut node.walk())
        .any(|child| child.kind() == kind)
}

fn modifier(node: Node<'_>, kind: &str) -> bool {
    node.named_child(0)
        .is_some_and(|n| n.kind() == "modifiers" && has_child(n, kind))
}

// Only the direct name belongs to the package/import, excluding package annotations.
fn dotted_name(node: Node<'_>, source: &str) -> Option<String> {
    let mut name = node
        .named_children(&mut node.walk())
        .find(|n| matches!(n.kind(), "identifier" | "scoped_identifier"))?;
    let mut parts = Vec::new();
    while name.kind() == "scoped_identifier" {
        parts.push(child_name_text(name, source)?);
        name = name.child_by_field_name("scope")?;
    }
    parts.push(&source[name.byte_range()]);
    parts.reverse();
    Some(parts.join("."))
}

// Only named type bodies may intervene between a member and the compilation unit.
// This excludes local declarations, anonymous classes and enum constant bodies.
fn enclosing_types(mut node: Node<'_>, source: &str) -> Option<(String, Visibility)> {
    let mut names = Vec::new();
    let mut visibility = Visibility::Public;
    loop {
        let mut parent = node.parent()?;
        if parent.kind() == "enum_body_declarations" {
            parent = parent.parent()?;
        }
        let implicit = matches!(parent.kind(), "interface_body" | "annotation_type_body");
        visibility = visibility.min(if modifier(node, "private") {
            Visibility::Private
        } else if implicit || modifier(node, "public") {
            Visibility::Public
        } else {
            Visibility::Restricted
        });
        match parent.kind() {
            "program" => break,
            "class_body" | "interface_body" | "annotation_type_body" | "enum_body" => {
                node = parent.parent()?;
                if node.kind() == "enum_constant" {
                    return None;
                }
                names.push(child_name_text(node, source)?);
            }
            _ => return None,
        }
    }
    names.reverse();
    Some((names.join("::"), visibility))
}

#[derive(Debug)]
struct JavaImport {
    is_static: bool,
}

impl core::ImportData for JavaImport {
    fn sort_key(&self) -> &str {
        if self.is_static { "static" } else { "type" }
    }
}

impl core::Language for JavaLang {
    type FileData = Vec<Target>;
    type State = core::ImportProviders<Target>;

    fn meta(&self) -> &'static LanguageMeta {
        &META
    }

    fn parse(&self, file: &RepoPath, bytes: &[u8]) -> core::ParsedFile<Self::FileData> {
        core::lower_tree(
            file,
            bytes,
            &META,
            &tree_sitter_java::LANGUAGE.into(),
            self.syntax(),
            Default::default,
            |path, source, tree, _| {
                let spans = extract(path, source, tree);
                let keys = targets(&spans);
                (spans, keys)
            },
        )
    }

    fn resolve(
        &self,
        cx: &core::ResolveCx<'_, Self>,
        span: &SymbolSpan,
        import: &core::ImportRef,
    ) -> ResolutionOutcome {
        let request = import.data::<JavaImport>().unwrap();
        let path = import.specifier.as_str();
        let targets = match (request.is_static, path.rsplit_once('.')) {
            (true, Some((owner, _))) => vec![Target::Type(canonical(owner))],
            (true, None) => vec![],
            (false, Some((owner, "*"))) => vec![
                Target::Package(canonical(owner)),
                Target::Type(canonical(owner)),
            ],
            (false, _) => vec![Target::Type(canonical(path))],
        };
        let test = |path: &str| META.is_test_path(Path::new(path));
        let include_tests = test(&span.file);
        let files = targets
            .iter()
            .flat_map(|key| cx.state.resolve(key))
            .filter(|file| include_tests || !test(file))
            .cloned()
            .collect::<BTreeSet<_>>();
        let mut result = ImportResolution::default();
        if files.is_empty() {
            let external = core::ExternalImport::new(ID, import.specifier.clone(), |ext, name| {
                core::dot_prefix_matches(&ext.specifier, name)
            });
            result.add(ImportDestination::External(external), None);
        }
        for file in files {
            result.add(ImportDestination::File(file), None);
        }
        select_names(cx, path, &mut result);
        result.into()
    }

    fn syntax(&self) -> &'static core::SyntaxRules {
        &core::SyntaxRules {
            comment_kinds: &["line_comment", "block_comment"],
            label_scope_kinds: &["constructor_declaration"],
            ..core::SyntaxRules::DEFAULT
        }
    }

    fn insert(&self, state: &mut Self::State, file: &RepoPath, _: Tier, data: &Self::FileData) {
        state.insert(file, data.clone());
    }

    fn remove(&self, state: &mut Self::State, file: &RepoPath, _: Tier, _: &Self::FileData) {
        state.remove(file);
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Target {
    Type(String),
    Package(String),
}

pub(crate) fn targets(spans: &[SymbolSpan]) -> Vec<Target> {
    let mut keys = Vec::new();
    for span in spans.iter().filter(|s| s.kind().is_type()) {
        if keys.is_empty() {
            keys.push(Target::Package(span.module_path.clone()));
        }
        keys.push(Target::Type(span.canonical_name().into_owned()));
    }
    keys
}

fn select_names(cx: &core::ResolveCx<'_, JavaLang>, path: &str, resolution: &mut ImportResolution) {
    if path.ends_with(".*") || !path.contains('.') {
        return;
    }
    let path = path.replace('.', "::");
    for target in &resolution.files {
        // A package can have different lengths across providers of the same dotted path.
        let Target::Package(package) = &cx.file_data(&target.file).unwrap()[0] else {
            unreachable!()
        };
        let qualified = path.strip_prefix(package).unwrap().trim_start_matches("::");
        resolution
            .names
            .insert(target.file.clone(), [qualified.to_owned()].into());
    }
}
