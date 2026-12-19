//! Luau declarations and literal module requests.

use ael_ast::RepoPath;
use ael_ast::core::{self, CoreLanguageConventions, LanguageMeta};
use ael_ast::resolve::ResolutionOutcome;
use std::path::Path;
use std::sync::LazyLock;

use tree_sitter::{Node, Query, QueryCursor, StreamingIterator, Tree};

use ael_ast::model::{
    DeclKind, ImportDestination, ImportRef, ImportResolution, LanguageCapabilities,
    LanguageMaturity, SymbolSpan,
};
use ael_ast::paths::{dir_of, normalize_rel_path};
use ael_ast::query::{
    DeclSpec, SpanBuilder, ancestors, compile_query, find_first_descendant_text,
    node_header_before, path_is_test_or_bench, path_module_parts, strip_quotes,
};

pub const ID: core::LanguageId = core::LanguageId::new("luau");
pub static META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions::EMPTY,
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "Luau",
    code_fence_tag: "luau",
    extensions: &["luau", "lua"],
    dir_entry_suffixes: &["/init.luau", "/init.lua"],
    accepts_dot_anchor_separator: true,
    accepts_source_roots: false,
    label_comment_forms: &["-- @ael-label <tag>"],
    notes: &[
        "Experimental. Add `experimental = [\"lang:luau\"]` under `[ael]` in `.ael/kcl.mod` to enable Luau.",
        "Only this opt-in claims `.lua` files. Relative string-literal `require` calls try `.luau`, `.lua`, `init.luau` and `init.lua` in order. Instance paths are unsupported.",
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
    b.language(LuauLang);
}

const SYMBOLS: &str = include_str!("symbols.scm");
static QUERY: LazyLock<Query> =
    LazyLock::new(|| compile_query(&tree_sitter_luau::LANGUAGE.into(), SYMBOLS));

/// Tree-sitter language adapter for Luau and Lua source files.
#[derive(Debug, Default, Clone, Copy)]
pub struct LuauLang;

fn extract(path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
    let mut out = SpanBuilder::new(
        &core::SyntaxRules::DEFAULT,
        path,
        path_module_parts(path, META.extensions).join("::"),
        source,
    );
    let test_file = path_is_test_or_bench(path);
    let mut cursor = QueryCursor::new();
    let src = source.as_bytes();
    let mut matches = cursor.matches(&QUERY, tree.root_node(), src);
    while let Some(m) = matches.next() {
        let captures = m.captures();
        let node = captures[0].node;
        match QUERY.capture_names()[captures[0].index as usize] {
            "require" => {
                let literal = captures[2].node;
                let raw = &source[literal.byte_range()];
                if literal
                    .named_children(&mut literal.walk())
                    .any(|n| n.kind() == "interpolation")
                {
                    continue;
                }
                let Some(module) = byte_string_path(raw) else {
                    continue;
                };
                if !module.is_empty() {
                    let mut import = ImportRef::simple(ID, module.as_str());
                    if module.starts_with("./")
                        || module.starts_with("../")
                        || module.starts_with("@self/")
                    {
                        import = import.with_flags(core::ImportFlags::RELATIVE);
                    }
                    out.push_import(node, module, import);
                }
            }
            "local" => {
                let ident = captures[1].node;
                let name = &source[ident.byte_range()];
                let kind = if ident.next_named_sibling().is_some_and(|attr| {
                    attr.kind() == "attribute" && &source[attr.byte_range()] == "<const>"
                }) {
                    DeclKind::Const
                } else {
                    DeclKind::Static
                };
                out.push_decl(
                    DeclSpec::new(node, kind, name).signature(local_signature(node, ident, source)),
                );
            }
            "type_alias" => {
                let Some(name) = node
                    .child_by_field_name("name")
                    .and_then(|n| find_first_descendant_text(n, "identifier", src))
                else {
                    continue;
                };
                let equals = node.children(&mut node.walk()).find(|n| n.kind() == "=");
                out.push_decl(
                    DeclSpec::new(node, DeclKind::TypeAlias, name)
                        .public(starts_with(node, "export") && !name.starts_with('_'))
                        .signature(node_header_before(node, src, equals)),
                );
            }
            "function" => {
                if let Some(decl) = function(node, source, test_file) {
                    out.push_decl(decl);
                }
            }
            _ => unreachable!("bundled Luau query"),
        }
    }
    out.finish()
}

fn module_file(
    cx: &core::ResolveCx<'_, LuauLang>,
    from: &str,
    import: &ImportRef,
) -> Option<String> {
    if !import.flags.contains(core::ImportFlags::RELATIVE) {
        return None;
    }
    let relative = match import.specifier.strip_prefix("@self/") {
        Some(child) if Path::new(from).file_stem()? == "init" => child,
        Some(_) => return None,
        None => &import.specifier,
    };
    let base = normalize_rel_path(dir_of(from), relative)?;
    if base
        .rsplit_once('.')
        .is_some_and(|(_, ext)| META.extensions.contains(&ext))
        && cx.files.has_indexed(&base)
    {
        return Some(base);
    }
    META.extensions
        .iter()
        .map(|ext| format!("{base}.{ext}"))
        .chain(
            META.dir_entry_suffixes
                .iter()
                .map(|suffix| format!("{base}{suffix}")),
        )
        .find(|path| cx.files.has_indexed(path))
}

fn local_signature(node: Node<'_>, ident: Node<'_>, source: &str) -> Option<String> {
    let list = ident.parent().unwrap();
    // Attributes and type annotations belong to the name up to the next comma.
    let mut position = 0;
    let mut end = list.end_byte();
    for comma in list.children(&mut list.walk()).filter(|n| n.kind() == ",") {
        if comma.start_byte() > ident.start_byte() {
            end = comma.start_byte();
            break;
        }
        position += 1;
    }
    if position == 0 && end == list.end_byte() {
        return node_header_before(node, source.as_bytes(), None);
    }
    let binding = source[ident.start_byte()..end].trim_end();
    let value = std::iter::successors(list.next_named_sibling(), Node::next_named_sibling)
        .find(|n| n.kind() == "expression_list")
        .and_then(|values| {
            values
                .named_children(&mut values.walk())
                .filter(|n| !n.is_extra())
                .nth(position)
        });
    Some(match value {
        Some(value) => format!("local {binding} = {}", &source[value.byte_range()]),
        None => format!("local {binding}"),
    })
}

fn starts_with(node: Node<'_>, keyword: &str) -> bool {
    node.child(0).is_some_and(|n| n.kind() == keyword)
}

fn function<'a>(node: Node<'a>, source: &'a str, test_file: bool) -> Option<DeclSpec<'a>> {
    if ancestors(node).any(|owner| {
        matches!(
            owner.kind(),
            "function_declaration" | "function_definition" | "function_expression"
        )
    }) {
        return None;
    }
    let mut target = node.child_by_field_name("name")?;
    let kind = if target.kind() == "method_index_expression" {
        DeclKind::Method
    } else {
        DeclKind::Function
    };
    let mut parts = Vec::new();
    while let Some(table) = target.child_by_field_name("table") {
        let field = target
            .child_by_field_name("field")
            .or_else(|| target.child_by_field_name("method"))?;
        parts.push(&source[field.byte_range()]);
        target = table;
    }
    parts.push(&source[target.byte_range()]);
    let name = parts[0];
    parts.reverse();
    let body = node
        .child_by_field_name("body")
        .or_else(|| node.children(&mut node.walk()).find(|n| n.kind() == "end"));
    Some(
        DeclSpec::new(node, kind, name)
            .qualified(parts.join("::"))
            .public(!starts_with(node, "local") && !name.starts_with('_'))
            .test(test_file || name.starts_with("test_"))
            .signature(node_header_before(node, source.as_bytes(), body)),
    )
}

fn byte_string_path(token: &str) -> Option<String> {
    if let Some(inner) = token.strip_prefix('[') {
        let (eq, body) = inner.split_once('[')?;
        let body = body.strip_suffix(&format!("]{eq}]"))?;
        return Some(
            body.strip_prefix("\r\n")
                .or_else(|| body.strip_prefix('\n'))
                .unwrap_or(body)
                .to_owned(),
        );
    }

    let raw = strip_quotes(token);
    let mut bytes = Vec::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(mut ch) = chars.next() {
        if ch == '\\' {
            ch = match chars.next()? {
                'x' => {
                    let byte = chars.next()?.to_digit(16)? * 16 + chars.next()?.to_digit(16)?;
                    bytes.push(byte as u8);
                    continue;
                }
                'u' => {
                    let braced = chars.next_if_eq(&'{').is_some();
                    let mut value = 0u32;
                    for _ in 0..if braced { 8 } else { 4 } {
                        value = value
                            .checked_mul(16)?
                            .checked_add(chars.next()?.to_digit(16)?)?;
                        if braced && chars.peek() == Some(&'}') {
                            break;
                        }
                    }
                    if braced {
                        chars.next_if_eq(&'}')?;
                    }
                    char::from_u32(value)?
                }
                'z' => {
                    while chars.next_if(char::is_ascii_whitespace).is_some() {}
                    continue;
                }
                c @ '0'..='9' => {
                    let mut value = c.to_digit(10)?;
                    for _ in 0..2 {
                        let Some(digit) = chars.next_if(char::is_ascii_digit) else {
                            break;
                        };
                        value = value * 10 + digit.to_digit(10)?;
                    }
                    bytes.push(u8::try_from(value).ok()?);
                    continue;
                }
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'a' => '\x07',
                'b' => '\x08',
                'f' => '\x0c',
                'v' => '\x0b',
                c => c,
            };
        }
        bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
    }
    String::from_utf8(bytes).ok()
}

impl core::Language for LuauLang {
    type FileData = ();
    type State = ();

    fn meta(&self) -> &'static LanguageMeta {
        &META
    }

    fn parse(&self, file: &RepoPath, bytes: &[u8]) -> core::ParsedFile<Self::FileData> {
        core::lower_tree(
            file,
            bytes,
            &META,
            &tree_sitter_luau::LANGUAGE.into(),
            self.syntax(),
            Default::default,
            |path, source, tree, _| (extract(path, source, tree), ()),
        )
    }

    fn resolve(
        &self,
        cx: &core::ResolveCx<'_, Self>,
        span: &SymbolSpan,
        import: &core::ImportRef,
    ) -> ResolutionOutcome {
        let mut result = ImportResolution::default();
        if let Some(file) = module_file(cx, &span.file, import) {
            result.add(ImportDestination::File(file), None);
        } else {
            let external = core::ExternalImport::new(ID, import.specifier.clone(), |ext, name| {
                core::slash_prefix_matches(&ext.specifier, name)
            });
            result.add(ImportDestination::External(external), None);
        }
        result.into()
    }

    fn recheck_direct_callers_on_provider_edit(&self) -> bool {
        true
    }
}
