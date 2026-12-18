//! GDScript script classes, nested declarations and literal resource dependencies.

use ael_ast::RepoPath;
use ael_ast::core::{self, CoreLanguageConventions, LanguageMeta};
use ael_ast::resolve::{ResolutionOutcome, Tier};
use std::path::Path;
use std::sync::LazyLock;

use tree_sitter::{Query, QueryCursor, StreamingIterator, Tree};

use ael_ast::model::{
    DeclKind, ImportDestination, ImportRef, ImportResolution, LanguageCapabilities,
    LanguageMaturity, SymbolSpan,
};
use ael_ast::paths::{dir_of, normalize_rel_path};
use ael_ast::query::{
    DeclSpec, SpanBuilder, ancestors, child_name_text, compile_query, node_header_before_trim,
    path_is_test_or_bench, path_module_parts, strip_quotes,
};

pub const ID: core::LanguageId = core::LanguageId::new("gdscript");
pub static META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions::EMPTY,
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "GDScript",
    code_fence_tag: "gdscript",
    extensions: &["gd"],
    dir_entry_suffixes: &[],
    accepts_dot_anchor_separator: true,
    accepts_source_roots: false,
    label_comment_forms: &["# @ael-label <tag>"],
    notes: &[
        "Experimental. Add `experimental = [\"lang:gdscript\"]` under `[ael]` in `.ael/kcl.mod` to enable GDScript.",
        "Named bases resolve through `class_name`. Literal paths in `extends`, `preload` and `load` resolve relative to the script or via a matching `res://` project suffix.",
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
    b.language(GdScriptLang);
}

const SYMBOLS: &str = include_str!("symbols.scm");
static QUERY: LazyLock<Query> =
    LazyLock::new(|| compile_query(&tree_sitter_gdscript::LANGUAGE.into(), SYMBOLS));

/// Tree-sitter language adapter for GDScript.
#[derive(Debug, Default, Clone, Copy)]
pub struct GdScriptLang;

fn resource_files(
    cx: &core::ResolveCx<'_, GdScriptLang>,
    from: &str,
    resource: &str,
) -> Vec<String> {
    if let Some(path) = resource.strip_prefix("res://") {
        let Some(path) = normalize_rel_path(".", path.trim_start_matches('/')) else {
            return vec![];
        };
        let files = cx.files.files_with_suffix(&path);
        for dir in core::enclosing_dirs(from).filter(|dir| !dir.is_empty()) {
            let candidate = format!("{dir}/{path}");
            if files.contains(&candidate) {
                return vec![candidate];
            }
        }
        return files;
    }
    normalize_rel_path(dir_of(from), resource)
        .filter(|path| cx.files.has_indexed(path))
        .into_iter()
        .collect()
}

fn extract(path: &Path, source: &str, tree: &Tree) -> (Vec<SymbolSpan>, Vec<String>) {
    let root = tree.root_node();
    let script = root
        .named_children(&mut root.walk())
        .find(|n| n.kind() == "class_name_statement")
        .and_then(|n| child_name_text(n, source));
    let mut out = SpanBuilder::new(
        &core::SyntaxRules::DEFAULT,
        path,
        path_module_parts(path, META.extensions).join("::"),
        source,
    );
    let test_file = path_is_test_or_bench(path);
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&QUERY, root, source.as_bytes());
    'items: while let Some(m) = matches.next() {
        let captures = m.captures();
        let node = captures[0].node;
        let tag = QUERY.capture_names()[captures[0].index as usize];
        if matches!(tag, "extends" | "load") {
            let target = captures.last().unwrap();
            let raw = &source[target.node.byte_range()];
            let raw = if raw.starts_with("r\"") || raw.starts_with("r'") {
                &raw[1..]
            } else {
                raw
            };
            let resource = strip_quotes(raw).trim_matches(['\'', '"']);
            if !resource.is_empty() && !resource.starts_with("uid://") {
                let mut import = ImportRef::simple(ID, resource);
                if QUERY.capture_names()[target.index as usize] != "class_ref" {
                    import = import.with_flags(core::ImportFlags::RELATIVE);
                }
                out.push_import(node, resource.to_owned(), import);
            }
            continue;
        }
        let Some(name) = child_name_text(node, source) else {
            continue;
        };
        let mut names = Vec::new();
        for owner in ancestors(node) {
            match owner.kind() {
                "function_definition" | "lambda" => continue 'items,
                "class_definition" => names.extend(child_name_text(owner, source)),
                _ => {}
            }
        }
        if tag != "class_name" {
            names.extend(script);
        }
        let kind = match tag {
            "class_name" | "class" => DeclKind::Class,
            "function" if names.is_empty() => DeclKind::Function,
            "function" => DeclKind::Method,
            "enum" => DeclKind::Enum,
            "const" | "signal" => DeclKind::Const,
            "static" => DeclKind::Static,
            _ => unreachable!("bundled GDScript query"),
        };
        names.reverse();
        names.push(name);
        let signature = node_header_before_trim(
            node,
            source.as_bytes(),
            node.child_by_field_name("body"),
            &[':'],
        );
        out.push_decl(
            DeclSpec::new(node, kind, name)
                .qualified(names.join("::"))
                .public(!name.starts_with('_'))
                .test(tag == "function" && (test_file || name.starts_with("test_")))
                .signature(signature),
        );
    }
    (
        out.finish(),
        script.into_iter().map(str::to_owned).collect(),
    )
}

impl core::Language for GdScriptLang {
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
            &tree_sitter_gdscript::LANGUAGE.into(),
            self.syntax(),
            Default::default,
            |path, source, tree, _| extract(path, source, tree),
        )
    }

    fn resolve(
        &self,
        cx: &core::ResolveCx<'_, Self>,
        span: &SymbolSpan,
        import: &core::ImportRef,
    ) -> ResolutionOutcome {
        let files = if import.flags.contains(core::ImportFlags::RELATIVE) {
            resource_files(cx, &span.file, &import.specifier)
        } else {
            cx.state.resolve(&import.specifier.to_string()).to_vec()
        };
        if files.len() > 1 && import.specifier.starts_with("res://") {
            return ResolutionOutcome {
                issues: vec![ael_ast::resolve::ResolutionIssue::Ambiguous { candidates: files }],
                ..Default::default()
            };
        }
        let mut result = ImportResolution::default();
        if files.is_empty() {
            let external = core::ExternalImport::new(ID, import.specifier.clone(), |ext, name| {
                core::slash_prefix_matches(&ext.specifier, name)
            });
            result.add(ImportDestination::External(external), None);
        }
        for file in files {
            result.add(ImportDestination::File(file), None);
        }
        result.into()
    }

    fn recheck_direct_callers_on_provider_edit(&self) -> bool {
        true
    }

    fn watches_provider(&self, _: Option<core::LanguageId>) -> bool {
        true
    }

    fn insert(&self, state: &mut Self::State, file: &RepoPath, _: Tier, data: &Self::FileData) {
        state.insert(file, data.clone());
    }

    fn remove(&self, state: &mut Self::State, file: &RepoPath, _: Tier, _: &Self::FileData) {
        state.remove(file);
    }
}
