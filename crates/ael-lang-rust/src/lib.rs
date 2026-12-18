//! Rust (`*.rs`) Tree-sitter query adapter and import resolver.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::{LazyLock, OnceLock};

use tree_sitter::{Language as TsLanguage, Node, Tree};

use ael_ast::model::{
    DeclKind, ExternalImport, ImportBinding, ImportDestination, ImportRef, ImportResolution,
    SymbolSpan,
};
use ael_ast::query::{
    DeclSpec, SpanBuilder, brace_or_semi_signature, hash_token, normalize_whitespace,
    path_module_parts,
};

mod cargo;
mod resolve;
use ael_ast::{
    RepoPath,
    core::{
        self, CoreLanguageConventions, LanguageMeta, ResolveCx, enclosing_dirs, nearest_in_dir,
    },
    model::{LanguageCapabilities, LanguageMaturity, SignatureMode},
    resolve::{ResolutionIssue, ResolutionOutcome, Tier},
};
pub use cargo::{CARGO_MODEL_ID, CargoModel};
pub(crate) use cargo::{CargoDepKind, CargoDepTarget, CargoPackageDecl};

pub const ID: core::LanguageId = core::LanguageId::new("rust");
pub static META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions::EMPTY,
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "Rust",
    code_fence_tag: "rust",
    extensions: &["rs"],
    dir_entry_suffixes: &["/mod.rs"],
    accepts_dot_anchor_separator: false,
    accepts_source_roots: false,
    label_comment_forms: &["// @ael-label <tag>", "/* @ael-label <tag> */"],
    notes: &[
        "Imports follow `pub use` re-exports through `lib.rs` and `mod.rs`.",
        "An inherent method and a trait method with the same name on one type are ambiguous. Anchor the type or a method with a unique name.",
        "Macro-generated items and tests may need an `impl.file` anchor or an indexed helper symbol.",
        "Imports inside `#[cfg(test)]` code do not count for `arch/forbidden-dep`.",
    ],
    capabilities: LanguageCapabilities {
        symbol_level_imports: true,
        has_transitive_includes: false,
        flat_namespace: false,
        precedent_requires_all_names: false,
    },
    maturity: LanguageMaturity::Stable,
};

pub fn register(b: &mut ael_ast::core::RegistryBuilder) {
    b.model(CargoModel);
    b.language(RustLang);
}

type Context<'a> = ResolveCx<'a, RustLang>;
fn external_crate(package: String) -> ExternalImport {
    core::ExternalImport::new(ID, package, rust_crate_matches)
}
fn rust_crate_matches(import: &core::ExternalImport, declared: &str) -> bool {
    import
        .specifier()
        .split(['-', '_'])
        .eq(declared.split(['-', '_']))
}

const MAX_REEXPORT_HOPS: usize = 12;

#[derive(Clone, Copy)]
struct RustKindIds {
    source_file: u16,
    declaration_list: u16,
    attribute_item: u16,
    inner_attribute_item: u16,
    visibility_modifier: u16,
    macro_definition: u16,
    line_comment: u16,
    block_comment: u16,
    mod_item: u16,
    impl_item: u16,
    trait_item: u16,
    struct_item: u16,
    enum_item: u16,
    type_item: u16,
    const_item: u16,
    static_item: u16,
    function_item: u16,
    function_signature_item: u16,
    use_declaration: u16,
    extern_crate_declaration: u16,
    macro_invocation: u16,
    expression_statement: u16,
    block: u16,
    let_declaration: u16,
    scoped_identifier: u16,
    scoped_type_identifier: u16,
    generic_type: u16,
    generic_function: u16,
    type_arguments: u16,
    bracketed_type: u16,
    token_tree: u16,
    identifier: u16,
    type_identifier: u16,
}

impl RustKindIds {
    fn new(lang: &TsLanguage) -> Self {
        let named = |k| lang.id_for_node_kind(k, true);
        Self {
            source_file: named("source_file"),
            declaration_list: named("declaration_list"),
            attribute_item: named("attribute_item"),
            inner_attribute_item: named("inner_attribute_item"),
            visibility_modifier: named("visibility_modifier"),
            macro_definition: named("macro_definition"),
            line_comment: named("line_comment"),
            block_comment: named("block_comment"),
            mod_item: named("mod_item"),
            impl_item: named("impl_item"),
            trait_item: named("trait_item"),
            struct_item: named("struct_item"),
            enum_item: named("enum_item"),
            type_item: named("type_item"),
            const_item: named("const_item"),
            static_item: named("static_item"),
            function_item: named("function_item"),
            function_signature_item: named("function_signature_item"),
            use_declaration: named("use_declaration"),
            extern_crate_declaration: named("extern_crate_declaration"),
            macro_invocation: named("macro_invocation"),
            expression_statement: named("expression_statement"),
            block: named("block"),
            let_declaration: named("let_declaration"),
            scoped_identifier: named("scoped_identifier"),
            scoped_type_identifier: named("scoped_type_identifier"),
            generic_type: named("generic_type"),
            generic_function: named("generic_function"),
            type_arguments: named("type_arguments"),
            bracketed_type: named("bracketed_type"),
            token_tree: named("token_tree"),
            identifier: named("identifier"),
            type_identifier: named("type_identifier"),
        }
    }
}

static RUST_KINDS: LazyLock<RustKindIds> =
    LazyLock::new(|| RustKindIds::new(&tree_sitter_rust::LANGUAGE.into()));

/// Tree-sitter language adapter for Rust (`*.rs`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RustLang;

fn core_import(path: &str, inline: bool) -> ImportRef {
    let mut import = ImportRef::simple(ID, path);
    if inline {
        import = import.with_flags(core::ImportFlags::INLINE);
    } else if let Some((module, symbol)) = path.rsplit_once("::")
        && !matches!(symbol, "*" | "self")
    {
        import = import
            .with_named_module(module)
            .with_named_symbols([symbol]);
    }
    let leaf = match path.rsplit("::").next().unwrap() {
        "*" => None,
        last => Some(smol_str::SmolStr::new(last)),
    };
    import.with_data(RustImportData::Path(leaf))
}

#[derive(Default)]
struct PendingAttrs {
    cfg_test: bool,
    is_test: bool,
    mod_path: Option<String>,
}

impl PendingAttrs {
    fn record_attribute_item(&mut self, attr_item: Node<'_>, src: &[u8]) {
        let Some(attr) = attr_item.named_child(0) else {
            return;
        };
        let Some(head) = attr.named_child(0) else {
            return;
        };
        let head_bytes = &src[head.byte_range()];
        if head_bytes == b"cfg" {
            if attr
                .child_by_field_name("arguments")
                .is_some_and(|tree| cfg_test_only(tree, src))
            {
                self.cfg_test = true;
            }
            return;
        }
        if head_bytes == b"path" {
            if let Some(val) = attr
                .child_by_field_name("value")
                .and_then(|v| rust_string(v, src))
            {
                self.mod_path = Some(val);
            }
            return;
        }
        if is_test_attr_node(head, src) {
            self.is_test = true;
        }
    }

    fn take(&mut self) -> Self {
        std::mem::take(self)
    }
}

fn is_test_attr_node(path: Node<'_>, src: &[u8]) -> bool {
    // Fast path for plain `#[test]` / `#[rstest]` / `#[wasm_bindgen_test]` identifiers.
    if path.child_count() == 0 {
        return matches!(
            &src[path.byte_range()],
            b"test" | b"rstest" | b"wasm_bindgen_test"
        );
    }
    let text = use_path(path, src);
    let trimmed = text.trim_start_matches("::");
    matches!(
        trimmed,
        "test"
            | "tokio::test"
            | "async_std::test"
            | "rstest"
            | "rstest::rstest"
            | "actix_rt::test"
            | "actix_web::test"
            | "wasm_bindgen_test"
    ) || (trimmed.starts_with("core::prelude::") && trimmed.ends_with("::test"))
}

/// Inspect a declaration's `visibility_modifier` child once, returning `(is_any_pub, is_plain_pub, is_restricted)`.
fn rust_visibility(node: Node<'_>, src: &[u8], vis_kind: u16) -> (bool, bool, bool) {
    let mut cursor = node.walk();
    if cursor.goto_first_child() {
        loop {
            let child = cursor.node();
            if child.kind_id() == vis_kind {
                let text = child.utf8_text(src).unwrap_or_default().trim();
                let is_any_pub = text.starts_with("pub");
                let is_plain_pub = text == "pub";
                let is_restricted = is_any_pub && text.contains('(');
                return (is_any_pub, is_plain_pub, is_restricted);
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
    (false, false, false)
}

fn extract(path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
    let ids = &*RUST_KINDS;
    let base_module = rust_module(path);
    let mut out = SpanBuilder::new(
        ael_ast::core::Language::syntax(&RustLang),
        path,
        base_module.clone(),
        source,
    );
    let src = source.as_bytes();

    struct ContainerFrame<'tree> {
        cursor: tree_sitter::TreeCursor<'tree>,
        done: bool,
        module_path: Rc<str>,
        enclosing_type: Option<Rc<str>>,
        in_cfg_test: bool,
        attrs: PendingAttrs,
    }

    fn make_frame<'tree>(
        container: Node<'tree>,
        module_path: Rc<str>,
        enclosing_type: Option<Rc<str>>,
        in_cfg_test: bool,
    ) -> ContainerFrame<'tree> {
        let mut cursor = container.walk();
        let done = !cursor.goto_first_child();
        ContainerFrame {
            cursor,
            done,
            module_path,
            enclosing_type,
            in_cfg_test,
            attrs: PendingAttrs::default(),
        }
    }

    let base_rc: Rc<str> = Rc::from(base_module.as_str());
    let mut stack = vec![make_frame(
        tree.root_node(),
        Rc::clone(&base_rc),
        None,
        false,
    )];

    while let Some(frame) = stack.last_mut() {
        if frame.done {
            stack.pop();
            continue;
        }
        let node = frame.cursor.node();
        frame.done = !frame.cursor.goto_next_sibling();

        if !node.is_named() || node.is_extra() {
            continue;
        }
        let kind_id = node.kind_id();
        if kind_id == ids.attribute_item {
            frame.attrs.record_attribute_item(node, src);
            continue;
        }
        if kind_id == ids.line_comment || kind_id == ids.block_comment {
            continue;
        }
        let attrs = frame.attrs.take();
        let item_cfg_test = frame.in_cfg_test || attrs.cfg_test;

        if kind_id == ids.use_declaration {
            if !item_cfg_test && let Some(arg) = node.child_by_field_name("argument") {
                let (is_reexport, _, _) = rust_visibility(node, src, ids.visibility_modifier);
                let mut imports = Vec::new();
                rust_imports_detailed(arg, src, &mut imports);
                for imp in imports {
                    out.push_import_in(
                        imp.node,
                        frame.module_path.to_string(),
                        imp.raw_path.clone(),
                        core_import(&imp.raw_path, false),
                        Some(ImportBinding {
                            local_name: imp.local_name,
                            is_reexport,
                        }),
                    );
                }
            }
            continue;
        }

        if kind_id == ids.mod_item {
            if let Some(body) = node
                .child_by_field_name("body")
                .filter(|b| b.kind_id() == ids.declaration_list)
                && let Some(name_node) = node
                    .child_by_field_name("name")
                    .filter(|n| n.kind_id() == ids.identifier)
                && let Ok(name) = name_node.utf8_text(src)
            {
                let nested = format!("{}::{name}", frame.module_path);
                let (_, is_plain_pub, _) = rust_visibility(node, src, ids.visibility_modifier);
                let is_public = !item_cfg_test && is_plain_pub;
                out.push_module(node, nested.clone(), name, nested.clone(), is_public);
                let next_enclosing = frame.enclosing_type.clone();
                stack.push(make_frame(
                    body,
                    Rc::from(nested),
                    next_enclosing,
                    item_cfg_test,
                ));
            }
            continue;
        }

        if kind_id == ids.impl_item {
            if let Some(body) = node
                .child_by_field_name("body")
                .filter(|b| b.kind_id() == ids.declaration_list)
            {
                let enclosing = frame.enclosing_type.clone().or_else(|| {
                    node.child_by_field_name("type")
                        .and_then(|ty| extract_rust_type_ident(ty, src))
                        .map(Rc::<str>::from)
                });
                let module_path = Rc::clone(&frame.module_path);
                stack.push(make_frame(body, module_path, enclosing, item_cfg_test));
            }
            continue;
        }

        if kind_id == ids.trait_item {
            if let Some(name_node) = node
                .child_by_field_name("name")
                .filter(|n| n.kind_id() == ids.type_identifier)
                && let Ok(name) = name_node.utf8_text(src)
            {
                let (_, is_plain_pub, is_restricted) =
                    rust_visibility(node, src, ids.visibility_modifier);
                out.push_decl(
                    DeclSpec::new(node, DeclKind::Trait, name)
                        .qualified(name.to_owned())
                        .module_path(frame.module_path.to_string())
                        .public(!item_cfg_test && is_plain_pub)
                        .restricted(is_restricted)
                        .signature(rust_signature(node, src)),
                );
                if let Some(body) = node
                    .child_by_field_name("body")
                    .filter(|b| b.kind_id() == ids.declaration_list)
                {
                    let enclosing = frame
                        .enclosing_type
                        .clone()
                        .or_else(|| Some(Rc::<str>::from(name)));
                    let module_path = Rc::clone(&frame.module_path);
                    stack.push(make_frame(body, module_path, enclosing, item_cfg_test));
                }
            }
            continue;
        }

        let (kind, expected_name_kind) = if kind_id == ids.struct_item {
            (DeclKind::Struct, ids.type_identifier)
        } else if kind_id == ids.enum_item {
            (DeclKind::Enum, ids.type_identifier)
        } else if kind_id == ids.type_item {
            (DeclKind::TypeAlias, ids.type_identifier)
        } else if kind_id == ids.const_item {
            (DeclKind::Const, ids.identifier)
        } else if kind_id == ids.static_item {
            (DeclKind::Static, ids.identifier)
        } else if kind_id == ids.function_item || kind_id == ids.function_signature_item {
            let k = if frame.enclosing_type.is_some() {
                DeclKind::Method
            } else {
                DeclKind::Function
            };
            (k, ids.identifier)
        } else {
            continue;
        };

        let Some(name_node) = node
            .child_by_field_name("name")
            .filter(|n| n.kind_id() == expected_name_kind)
        else {
            continue;
        };
        let Ok(name) = name_node.utf8_text(src) else {
            continue;
        };
        let qualified = match kind {
            DeclKind::Method | DeclKind::TypeAlias | DeclKind::Const => {
                qualify_in_type(frame.enclosing_type.as_deref(), name)
            }
            _ => name.to_owned(),
        };
        let is_test = kind == DeclKind::Function && kind_id == ids.function_item && attrs.is_test;
        let (_, is_plain_pub, is_restricted) = rust_visibility(node, src, ids.visibility_modifier);

        out.push_decl(
            DeclSpec::new(node, kind, name)
                .qualified(qualified)
                .module_path(frame.module_path.to_string())
                .public(!item_cfg_test && is_plain_pub)
                .restricted(is_restricted)
                .test(is_test)
                .signature(rust_signature(node, src)),
        );
    }

    InlineImports {
        out: &mut out,
        seen: BTreeSet::new(),
        ids,
    }
    .walk(tree.root_node(), &base_module);

    out.finish()
}

/// Derive `(crate_ident, crate_root)` for a Rust workspace member module path such as
/// `"crates::ael-mcp::src::lib"` -> `Some(("ael_mcp", "crates::ael-mcp::src"))`.
///
/// Returns `None` for single-crate (`"crate"`) or non-`src` paths.
fn workspace_crate_ident_and_root(module: &str) -> Option<(String, &str)> {
    let crate_root = rust_crate_root(module);
    let prefix = crate_root.strip_suffix("::src")?;
    let pkg = prefix.rsplit("::").next()?;
    (!pkg.is_empty()).then(|| (pkg.replace('-', "_"), crate_root))
}

/// Normalize a Rust module path to its logical key (stripping virtual workspace `::lib`/`::main`).
fn logical_rust_module_key(from_module: &str) -> String {
    let root = rust_crate_root(from_module);
    logical_rust_module(from_module, root).into_owned()
}

/// Derive the crate-root module prefix for `from_module`.
///
/// Single-crate layouts (`src/...`) use `"crate"`; Cargo workspace members
/// (`crates/foo/src/...`, `packages/bar/src/...`) use `"<prefix>::src"`.
fn rust_crate_root(from_module: &str) -> &str {
    if from_module == "crate" || from_module.starts_with("crate::") {
        return "crate";
    }
    if let Some(pos) = from_module.rfind("::src::") {
        return &from_module[..pos + "::src".len()];
    }
    if from_module.ends_with("::src") {
        return from_module;
    }
    "crate"
}

/// Strip the virtual `::lib` / `::main` segment from a workspace member's crate-root module path
/// when normalizing `self::` / `super::` imports.
fn logical_rust_module<'a>(from_module: &'a str, crate_root: &'a str) -> Cow<'a, str> {
    if crate_root == "crate" {
        return Cow::Borrowed(from_module);
    }
    if let Some(rest) = from_module
        .strip_prefix(crate_root)
        .and_then(|s| s.strip_prefix("::"))
    {
        if matches!(rest, "lib" | "main") {
            return Cow::Borrowed(crate_root);
        }
        if let Some(tail) = rest
            .strip_prefix("lib::")
            .or_else(|| rest.strip_prefix("main::"))
        {
            return Cow::Owned(format!("{crate_root}::{tail}"));
        }
    }
    Cow::Borrowed(from_module)
}

/// Derive the canonical Rust module path for a repository-relative file path.
fn rust_module(path: &Path) -> String {
    let mut parts = path_module_parts(path, &["rs"]);
    let stem = parts.pop().unwrap_or_default();
    if parts.first() == Some(&"src") {
        parts[0] = "crate";
    }
    if parts.is_empty()
        || (stem != "mod" && !(parts == ["crate"] && matches!(stem, "lib" | "main")))
    {
        parts.push(stem);
    }
    parts.join("::")
}

/// Resolve `crate`, `self` and `super` relative to the logical module, stopping at its crate boundary.
fn resolve_rust_path(raw: &str, crate_root: &str, logical: Cow<'_, str>) -> Option<String> {
    let (first, rest) = raw.split_once("::").unwrap_or((raw, ""));
    match first {
        "crate" => Some(append_path(crate_root, rest)),
        "self" => Some(append_path(&logical, rest)),
        "super" => {
            let mut parent = logical.as_ref();
            let mut relative = raw;
            loop {
                if parent == crate_root {
                    return None;
                }
                parent = parent.rsplit_once("::")?.0;
                if relative == "super" {
                    return Some(parent.to_owned());
                }
                relative = relative.strip_prefix("super::")?;
                if relative != "super" && !relative.starts_with("super::") {
                    return Some(format!("{parent}::{relative}"));
                }
            }
        }
        _ => None,
    }
}

fn append_path(base: &str, tail: &str) -> String {
    if tail.is_empty() {
        base.to_owned()
    } else {
        format!("{base}::{tail}")
    }
}

fn qualify_in_type(enclosing_type: Option<&str>, name: &str) -> String {
    enclosing_type.map_or_else(|| name.to_string(), |ty| format!("{ty}::{name}"))
}

struct ExtractedRustImport<'a> {
    node: Node<'a>,
    raw_path: String,
    local_name: Option<String>,
}

fn rust_imports_detailed<'a>(node: Node<'a>, src: &[u8], out: &mut Vec<ExtractedRustImport<'a>>) {
    let mut stack = vec![(node, String::new())];
    while let Some((node, mut prefix)) = stack.pop() {
        match node.kind() {
            "scoped_use_list" => {
                if let Some(path) = node.child_by_field_name("path") {
                    prefix.push_str(&use_path(path, src));
                    prefix.push_str("::");
                }
                if let Some(list) = node.child_by_field_name("list") {
                    stack.push((list, prefix));
                }
            }
            "use_list" => stack.extend(
                named_child_nodes(node)
                    .into_iter()
                    .rev()
                    .filter(|n| !n.is_extra())
                    .map(|n| (n, prefix.clone())),
            ),
            _ => {
                let path = node
                    .child_by_field_name("path")
                    .filter(|_| node.kind() == "use_as_clause")
                    .unwrap_or(node);
                prefix.push_str(&use_path(path, src));
                let raw_path = prefix.strip_suffix("::self").unwrap_or(&prefix).to_owned();
                let local_name = node
                    .child_by_field_name("alias")
                    .and_then(|a| a.utf8_text(src).ok())
                    .or_else(|| raw_path.rsplit("::").next())
                    .filter(|s| !s.is_empty() && *s != "_")
                    .map(|s| s.trim_start_matches("r#").to_owned());
                out.push(ExtractedRustImport {
                    node,
                    raw_path,
                    local_name,
                });
            }
        }
    }
}

fn use_path(node: Node<'_>, src: &[u8]) -> String {
    let mut path = String::new();
    let mut pending = vec![node];
    while let Some(token) = pending.pop() {
        if token.is_extra() {
            continue;
        }
        if token.child_count() == 0 {
            path.push_str(
                token
                    .utf8_text(src)
                    .unwrap_or_default()
                    .trim_start_matches("r#"),
            );
        } else {
            pending.extend(all_child_nodes(token).into_iter().rev());
        }
    }
    path
}

fn rust_string(node: Node<'_>, src: &[u8]) -> Option<String> {
    let text = node.utf8_text(src).ok()?;
    match node.kind() {
        "string_literal" => serde_json::from_str(text).ok(),
        "raw_string_literal" => Some(text.split_once('"')?.1.rsplit_once('"')?.0.into()),
        _ => None,
    }
}

fn attributes(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    std::iter::successors(node.prev_named_sibling(), Node::prev_named_sibling)
        .filter(|n| !n.is_extra())
        .map_while(|n| {
            (n.kind() == "attribute_item")
                .then(|| n.named_child(0))
                .flatten()
        })
}

struct InlineImports<'a, 'src> {
    out: &'a mut SpanBuilder<'src>,
    seen: BTreeSet<(String, String, usize)>,
    ids: &'static RustKindIds,
}

impl InlineImports<'_, '_> {
    fn emit(&mut self, node: Node<'_>, module: &str, path: String) {
        let line = node.start_position().row + 1;
        if self.seen.insert((module.to_string(), path.clone(), line)) {
            self.out.push_import_in(
                node,
                module.to_string(),
                path.clone(),
                core_import(&path, true),
                None,
            );
        }
    }

    fn walk(&mut self, root: Node<'_>, module_path: &str) {
        let src = self.out.source();
        let ids = self.ids;

        struct WalkFrame<'tree> {
            cursor: tree_sitter::TreeCursor<'tree>,
            done: bool,
            module: Rc<str>,
            parent_is_decl_container: bool,
            attrs: PendingAttrs,
        }

        fn make_frame<'tree>(
            node: Node<'tree>,
            module: Rc<str>,
            parent_is_decl_container: bool,
        ) -> WalkFrame<'tree> {
            let mut cursor = node.walk();
            let done = !cursor.goto_first_child();
            WalkFrame {
                cursor,
                done,
                module,
                parent_is_decl_container,
                attrs: PendingAttrs::default(),
            }
        }

        let mut stack = vec![make_frame(
            root,
            Rc::from(module_path),
            root.kind_id() == ids.source_file || root.kind_id() == ids.declaration_list,
        )];

        while let Some(frame) = stack.last_mut() {
            if frame.done {
                stack.pop();
                continue;
            }
            let node = frame.cursor.node();
            frame.done = !frame.cursor.goto_next_sibling();

            if !node.is_named() {
                continue;
            }
            let kind_id = node.kind_id();
            if kind_id == ids.attribute_item {
                frame.attrs.record_attribute_item(node, src);
                continue;
            }
            if kind_id == ids.line_comment || kind_id == ids.block_comment || node.is_extra() {
                continue;
            }
            let attrs = frame.attrs.take();
            if kind_id == ids.inner_attribute_item
                || kind_id == ids.visibility_modifier
                || kind_id == ids.macro_definition
            {
                continue;
            }

            if kind_id == ids.function_item {
                if attrs.cfg_test || attrs.is_test {
                    continue;
                }
            } else if kind_id == ids.mod_item {
                if attrs.cfg_test {
                    continue;
                }
                if let Some(path) = attrs.mod_path {
                    self.file_import(node, path);
                }
                if let Some(body) = node.child_by_field_name("body") {
                    let next_mod: Rc<str> = Rc::from(
                        node.child_by_field_name("name")
                            .and_then(|n| n.utf8_text(src).ok())
                            .map_or_else(
                                || frame.module.to_string(),
                                |name| format!("{}::{name}", frame.module),
                            ),
                    );
                    let is_decl = body.kind_id() == ids.declaration_list;
                    stack.push(make_frame(body, next_mod, is_decl));
                }
                continue;
            } else if kind_id == ids.impl_item
                || kind_id == ids.struct_item
                || kind_id == ids.enum_item
                || kind_id == ids.trait_item
                || kind_id == ids.type_item
                || kind_id == ids.const_item
                || kind_id == ids.static_item
                || kind_id == ids.expression_statement
                || kind_id == ids.block
                || kind_id == ids.let_declaration
            {
                if attrs.cfg_test {
                    continue;
                }
            } else if kind_id == ids.extern_crate_declaration {
                if !attrs.cfg_test
                    && let Some(name) = node.child_by_field_name("name")
                {
                    let module = Rc::clone(&frame.module);
                    self.emit(node, &module, use_path(name, src));
                }
                continue;
            } else if kind_id == ids.macro_invocation {
                if attrs.cfg_test {
                    continue;
                }
                if node
                    .child_by_field_name("macro")
                    .is_some_and(|n| &src[n.byte_range()] == b"include")
                {
                    let mut mcur = node.walk();
                    if let Some(path) = node
                        .named_children(&mut mcur)
                        .find(|n| n.kind_id() == ids.token_tree)
                        .and_then(|n| {
                            let mut tcur = n.walk();
                            n.named_children(&mut tcur).find(|child| !child.is_extra())
                        })
                        .and_then(|n| rust_string(n, src))
                    {
                        self.file_import(node, path);
                    }
                }
                if is_non_code_rust_macro(node, src) {
                    continue;
                }
            } else if kind_id == ids.use_declaration {
                if frame.parent_is_decl_container || attrs.cfg_test {
                    continue;
                }
                if let Some(arg) = node.child_by_field_name("argument") {
                    let module = Rc::clone(&frame.module);
                    let mut imports = Vec::new();
                    rust_imports_detailed(arg, src, &mut imports);
                    for imp in imports {
                        self.emit(node, &module, imp.raw_path);
                    }
                }
                continue;
            } else if kind_id == ids.scoped_identifier || kind_id == ids.scoped_type_identifier {
                let module = Rc::clone(&frame.module);
                if let Some(path) = extract_scoped_rust_path(node, src)
                    && should_emit_inline_rust_path(&path)
                {
                    self.emit(node, &module, path);
                }
                // Still descend into generic type arguments and `<T as Trait>` bracketed types so
                // `Allowed::<crate::tx::Secret>::new()` and `<T as crate::tx::Trait>::f` are caught
                // without re-emitting inner prefixes of this same scoped path.
                let mut nested = vec![node];
                let mut to_push = Vec::new();
                while let Some(parent) = nested.pop() {
                    let mut ncur = parent.walk();
                    if ncur.goto_first_child() {
                        loop {
                            let child = ncur.node();
                            if child.is_named() {
                                let ck = child.kind_id();
                                if ck == ids.type_arguments || ck == ids.bracketed_type {
                                    to_push.push(child);
                                } else if ck == ids.scoped_identifier
                                    || ck == ids.scoped_type_identifier
                                    || ck == ids.generic_type
                                    || ck == ids.generic_function
                                {
                                    nested.push(child);
                                }
                            }
                            if !ncur.goto_next_sibling() {
                                break;
                            }
                        }
                    }
                }
                for child in to_push.into_iter().rev() {
                    stack.push(make_frame(child, Rc::clone(&module), false));
                }
                continue;
            } else if kind_id == ids.token_tree {
                if memchr::memmem::find(&src[node.byte_range()], b"::").is_some() {
                    let module = Rc::clone(&frame.module);
                    self.token_tree(node, &module);
                }
                continue;
            }

            if node.named_child_count() > 0 {
                let module = Rc::clone(&frame.module);
                let is_decl = kind_id == ids.declaration_list;
                stack.push(make_frame(node, module, is_decl));
            }
        }
    }

    fn file_import(&mut self, node: Node<'_>, path: String) {
        self.out.push_import(
            node,
            path.clone(),
            ImportRef::simple(ID, path.as_str()).with_data(RustImportData::File),
        );
    }

    fn token_tree(&mut self, node: Node<'_>, module_path: &str) {
        let src = self.out.source();
        // Retain a resume position for each nested tree without recursing.
        let mut stack = vec![(all_child_nodes(node), 0)];
        let text = |n: Node<'_>| n.utf8_text(src).unwrap_or_default().trim();
        while let Some((children, pos)) = stack.last_mut() {
            let i = *pos;
            let Some(&child) = children.get(i) else {
                stack.pop();
                continue;
            };
            *pos += 1;
            if child.kind() == "token_tree" {
                if i < 2
                    || text(children[i - 1]) != "!"
                    || !is_non_code_macro_name(text(children[i - 2]))
                {
                    stack.push((all_child_nodes(child), 0));
                }
                continue;
            }
            let head = text(child);
            if child.kind() != "identifier" && !matches!(head, "crate" | "self" | "super") {
                continue;
            }
            let mut path = head.trim_start_matches("r#").to_owned();
            while let [sep, next, ..] = &children[*pos..]
                && text(*sep) == "::"
            {
                let segment = text(*next).trim_start_matches("r#");
                if segment.is_empty()
                    || !segment
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    break;
                }
                path.push_str("::");
                path.push_str(segment);
                *pos += 2;
            }
            if *pos > i + 1 {
                self.emit(child, module_path, path);
            }
        }
    }
}

fn named_child_nodes(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn all_child_nodes(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .filter(|n| !n.is_extra())
        .collect()
}

fn extract_scoped_rust_path(mut node: Node<'_>, src: &[u8]) -> Option<String> {
    let mut parts = Vec::new();
    loop {
        let name = match node.kind() {
            "scoped_identifier" | "scoped_type_identifier" => node.child_by_field_name("name")?,
            "generic_type" => {
                node = node.child_by_field_name("type")?;
                continue;
            }
            "identifier" | "type_identifier" | "crate" | "super" | "self" | "metavariable" => node,
            _ => return None,
        };
        let text = name.utf8_text(src).ok()?.trim();
        if !text.is_empty() {
            parts.push(text);
        }
        if name == node {
            break;
        }
        let Some(path) = node.child_by_field_name("path") else {
            if !parts.is_empty() && node.children(&mut node.walk()).any(|n| n.kind() == "::") {
                parts.push("");
            }
            break;
        };
        node = path;
    }
    parts.reverse();
    (!parts.is_empty()).then(|| parts.join("::").replace("r#", ""))
}

fn should_emit_inline_rust_path(path: &str) -> bool {
    let absolute = path.strip_prefix("::");
    let Some((first, rest)) = absolute.unwrap_or(path).split_once("::") else {
        return false;
    };
    if rest.is_empty() || matches!(first, "std" | "core" | "alloc") {
        return false;
    }
    // Relative inline paths must start like crate names, excluding primitive types.
    const PRIMITIVES: &[&str] = &[
        "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32",
        "i64", "i128", "isize", "f32", "f64",
    ];
    absolute.is_some()
        || (first.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
            && !PRIMITIVES.contains(&first))
}

fn rust_signature(node: Node<'_>, src: &[u8]) -> Option<String> {
    let mut omit_ranges = Vec::new();
    if matches!(node.kind(), "function_item" | "function_signature_item")
        && let Some(params) = node.child_by_field_name("parameters")
    {
        collect_by_value_mut_bindings(params, &mut omit_ranges);
    }
    if omit_ranges.is_empty() {
        return brace_or_semi_signature(node, src, node.child_by_field_name("body"));
    }
    let header_end = node
        .child_by_field_name("body")
        .filter(|b| src.get(b.start_byte()) == Some(&b'{'))
        .or_else(|| {
            node.child_count()
                .checked_sub(1)
                .and_then(|idx| node.child(idx))
                .filter(|child| child.kind() == ";")
        })
        .map_or(node.end_byte(), |boundary| boundary.start_byte());
    let base = node.start_byte();
    let header = std::str::from_utf8(&src[base..header_end]).ok()?;
    omit_ranges.sort_unstable();
    let mut spliced = String::with_capacity(header.len());
    let mut cursor = base;
    for (start, end) in omit_ranges {
        if start < cursor || end > header_end {
            continue;
        }
        spliced.push_str(&header[cursor - base..start - base]);
        let rest = &header[end - base..];
        cursor = header_end - rest.trim_start().len();
    }
    spliced.push_str(&header[cursor - base..]);
    let cleaned = normalize_whitespace(&spliced);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Collect byte spans of local by-value `mut` binding modifiers (`mut self`, `mut x: T`,
/// `(mut a, b): (T, U)`, `ref mut x: T`) that do not affect a Rust function's public ABI/API.
/// Preserves reference/pointer mutability (`&mut self`, `&'a mut self`, `x: &mut T`, `x: *mut T`).
fn collect_by_value_mut_bindings(params: Node<'_>, out: &mut Vec<(usize, usize)>) {
    let mut collect = |node: Node<'_>| {
        for token in node.children(&mut node.walk()) {
            if matches!(token.kind(), "mutable_specifier" | "mut") {
                out.push((token.start_byte(), token.end_byte()));
            }
        }
    };
    let mut patterns = Vec::new();
    for param in params.named_children(&mut params.walk()) {
        match param.kind() {
            "self_parameter" if !param.children(&mut param.walk()).any(|n| n.kind() == "&") => {
                collect(param)
            }
            "parameter" => {
                collect(param);
                patterns.extend(param.child_by_field_name("pattern"));
            }
            _ => {}
        }
    }
    while let Some(node) = patterns.pop() {
        if matches!(node.kind(), "mut_pattern" | "ref_pattern") {
            collect(node);
        }
        patterns.extend(node.named_children(&mut node.walk()));
    }
}

fn is_non_code_rust_macro(node: Node<'_>, src: &[u8]) -> bool {
    node.child_by_field_name("macro")
        .and_then(|n| n.utf8_text(src).ok())
        .is_some_and(|path| is_non_code_macro_name(path.rsplit("::").next().unwrap().trim()))
}

fn is_non_code_macro_name(name: &str) -> bool {
    const MACROS: &[&str] = &[
        "stringify",
        "concat",
        "include_str",
        "include_bytes",
        "env",
        "option_env",
        "file",
        "line",
        "column",
        "module_path",
        "compile_error",
        "cfg",
        "cfg_attr",
    ];
    MACROS.contains(&name)
}

/// Extract top-level external `mod <name>;` declarations (without inline bodies) from a Rust crate
/// root (`lib.rs` or `main.rs`) for Cargo target membership tracking.
fn extract_rust_external_mod_decls(root: Node<'_>, src: &[u8]) -> BTreeSet<String> {
    let mut mods = BTreeSet::new();
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        if child.kind() == "mod_item"
            && child.child_by_field_name("body").is_none()
            && !has_cfg_test_attribute(child, src)
            && let Some(name) = child
                .child_by_field_name("name")
                .and_then(|n| n.utf8_text(src).ok())
        {
            mods.insert(name.trim().to_string());
        }
    }
    mods
}

/// Extract identifiers referenced in non-test production code of a Rust file (for bounding
/// consumer wildcard `use crate::facade::*;` expansion to actually referenced symbols).
fn extract_rust_used_idents(root: Node<'_>, src: &[u8]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if skip_item(node, src) {
            continue;
        }
        match node.kind() {
            "use_declaration" | "string_literal" | "raw_string_literal" => continue,
            "macro_invocation" if is_non_code_rust_macro(node, src) => continue,
            "identifier" | "type_identifier" => {
                // A name field declares a binding or finishes a qualified path. A struct
                // expression is the exception: its constructor can come from the glob.
                if let Some(parent) = node.parent()
                    && parent.kind() != "struct_expression"
                    && parent.child_by_field_name("name") == Some(node)
                {
                    continue;
                }
                if let Ok(text) = node.utf8_text(src)
                    && !text.trim().is_empty()
                {
                    out.insert(text.trim().to_owned());
                }
            }
            _ => stack.extend(node.named_children(&mut node.walk())),
        }
    }
    out
}

fn skip_item(node: Node<'_>, src: &[u8]) -> bool {
    match node.kind() {
        "attribute_item"
        | "inner_attribute_item"
        | "visibility_modifier"
        | "macro_definition"
        | "line_comment"
        | "block_comment" => true,
        "function_item" => has_cfg_test_attribute(node, src) || has_test_attribute(node, src),
        "mod_item" | "impl_item" | "struct_item" | "enum_item" | "trait_item" | "type_item"
        | "const_item" | "static_item" | "macro_invocation" => has_cfg_test_attribute(node, src),
        _ => false,
    }
}

fn has_cfg_test_attribute(node: Node<'_>, src: &[u8]) -> bool {
    attributes(node).any(|attr| {
        attr.named_child(0)
            .is_some_and(|n| n.utf8_text(src) == Ok("cfg"))
            && attr
                .child_by_field_name("arguments")
                .is_some_and(|tree| cfg_test_only(tree, src))
    })
}

/// Evaluate under test=false. Unknown predicates and excessive nesting cannot
/// prove exclusion. Only commas at the current token-tree level split operands.
fn cfg_test_only(tree: Node<'_>, src: &[u8]) -> bool {
    let mut values: Vec<Option<bool>> = Vec::new();
    let mut work = vec![(tree, "cfg", 0, None)];
    while let Some((tree, op, depth, start)) = work.pop() {
        if depth > 128 {
            return false;
        }
        if let Some(start) = start {
            let args = &values[start..];
            let value = match (op, args) {
                ("cfg", [v]) => *v,
                ("not", [v]) => v.map(|b: bool| !b),
                ("all", args) if args.contains(&Some(false)) => Some(false),
                ("any", args) if args.contains(&Some(true)) => Some(true),
                ("all" | "any", args) if !args.contains(&None) => Some(op == "all"),
                _ => None,
            };
            values.truncate(start);
            values.push(value);
            continue;
        }
        work.push((tree, op, depth, Some(values.len())));
        let tokens = all_child_nodes(tree);
        let Some(inner) = tokens.get(1..tokens.len().saturating_sub(1)) else {
            return false;
        };
        for arg in inner.split(|n| n.kind() == ",").filter(|a| !a.is_empty()) {
            match arg {
                [n] if n.utf8_text(src) == Ok("test") => values.push(Some(false)),
                [name, child] if child.kind() == "token_tree" => work.push((
                    *child,
                    name.utf8_text(src).unwrap_or_default(),
                    depth + 1,
                    None,
                )),
                _ => values.push(None),
            }
        }
    }
    values == [Some(false)]
}

fn has_test_attribute(node: Node<'_>, src: &[u8]) -> bool {
    attributes(node).any(|attr| {
        attr.named_child(0).is_some_and(|path| {
            let path = use_path(path, src);
            let path = path.trim_start_matches("::");
            matches!(
                path,
                "test"
                    | "tokio::test"
                    | "async_std::test"
                    | "rstest"
                    | "rstest::rstest"
                    | "actix_rt::test"
                    | "actix_web::test"
                    | "wasm_bindgen_test"
            ) || (path.starts_with("core::prelude::") && path.ends_with("::test"))
        })
    })
}

fn extract_rust_type_ident(node: Node<'_>, src: &[u8]) -> Option<String> {
    let mut cur = node;
    loop {
        match cur.kind() {
            "type_identifier" | "identifier" => {
                return cur.utf8_text(src).ok().map(ToOwned::to_owned);
            }
            "generic_type" => cur = cur.child_by_field_name("type")?,
            "scoped_type_identifier" => cur = cur.child_by_field_name("name")?,
            _ => {
                let text = cur.utf8_text(src).ok()?;
                let base = text.split('<').next().unwrap_or(text).trim();
                let leaf = base.rsplit("::").next().unwrap_or(base).trim();
                return (!leaf.is_empty()).then(|| leaf.to_string());
            }
        }
    }
}

/// Walk the original syntax, before any whitespace normalization. Only a method's
/// implementation is opaque. Blocks in associated constants are contract data.
fn hash_contract_tokens(root: Node<'_>, src: &[u8]) -> String {
    const COMMA_LISTS: &[&str] = &[
        "parameters",
        "type_parameters",
        "arguments",
        "type_arguments",
        "where_clause",
        "ordered_field_declaration_list",
        "field_declaration_list",
        "enum_variant_list",
        "array_expression",
        "formal_parameters",
        "tuple_type",
        "tuple_expression",
    ];
    let mut hasher = blake3::Hasher::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        let kind = node.kind();
        if kind == "block"
            && root.kind() == "trait_item"
            && let Some(method) = node.parent().filter(|n| n.kind() == "function_item")
            && let Some(body) = method.parent().filter(|n| n.kind() == "declaration_list")
            && body.parent() == Some(root)
        {
            hash_token(&mut hasher, b"{ ... }");
        } else if node.child_count() == 0
            || matches!(
                kind,
                "string" | "string_literal" | "raw_string_literal" | "char_literal"
            )
        {
            hash_token(&mut hasher, &src[node.byte_range()]);
        } else {
            let mut cursor = node.walk();
            let children: Vec<_> = node
                .children(&mut cursor)
                .filter(|child| !["line_comment", "block_comment"].contains(&child.kind()))
                .collect();
            for (i, child) in children.iter().enumerate().rev() {
                // In traits, (T,) and (T) are different types.
                let tuple = root.kind() == "trait_item"
                    && matches!(kind, "tuple_type" | "tuple_expression")
                    && children.len() == 4;
                let cosmetic = child.kind() == ","
                    && !tuple
                    && COMMA_LISTS.contains(&kind)
                    && children
                        .get(i + 1)
                        .is_none_or(|next| matches!(next.kind(), ")" | "]" | "}" | ">"));
                if !cosmetic {
                    stack.push(*child);
                }
            }
        }
    }
    hasher.finalize().to_hex().to_string()
}

#[derive(Debug, PartialEq, Eq)]
enum RustImportData {
    Path(Option<smol_str::SmolStr>),
    File,
}

impl core::ImportData for RustImportData {
    fn sort_key(&self) -> &str {
        match self {
            Self::Path(_) => "path",
            Self::File => "file",
        }
    }

    fn mentions(&self, name: &str) -> Option<ael_ast::model::ImportMention> {
        match self {
            Self::Path(Some(last)) => Some(ael_ast::model::ImportMention {
                matches: last.as_str() == name,
                precise: true,
            }),
            Self::Path(None) | Self::File => None,
        }
    }
}

fn import_path(span: &SymbolSpan) -> Option<&str> {
    let import = span.import_ref()?;
    matches!(import.data::<RustImportData>()?, RustImportData::Path(_))
        .then_some(import.specifier.as_str())
}
impl core::Language for RustLang {
    type State = RustState;
    type FileData = RustFileRouting;
    fn meta(&self) -> &'static LanguageMeta {
        &META
    }
    fn syntax(&self) -> &'static core::SyntaxRules {
        &core::SyntaxRules {
            comment_kinds: &["line_comment", "block_comment"],
            signature_mode: |k| {
                if k == DeclKind::Trait {
                    SignatureMode::Contract
                } else {
                    SignatureMode::Header
                }
            },
            hash_contract: Some(hash_contract_tokens),
            ..core::SyntaxRules::DEFAULT
        }
    }
    fn models(&self) -> &'static [core::ProjectModelId] {
        &[CARGO_MODEL_ID]
    }
    fn parse(&self, path: &RepoPath, bytes: &[u8]) -> core::ParsedFile<RustFileRouting> {
        core::lower_tree(
            path,
            bytes,
            &META,
            &tree_sitter_rust::LANGUAGE.into(),
            self.syntax(),
            RustFileRouting::default,
            |p, s, tree, _| {
                let spans = extract(p, s, tree);
                let facts = RustFileRouting::extract(path, tree.root_node(), s.as_bytes(), &spans);
                (spans, facts)
            },
        )
    }
    fn invalidate_models(&self, state: &mut RustState) {
        state.rust_crates.take();
    }

    fn insert(&self, state: &mut RustState, _: &RepoPath, _: Tier, _: &RustFileRouting) {
        *state = RustState::default();
    }
    fn remove(&self, state: &mut RustState, _: &RepoPath, _: Tier, _: &RustFileRouting) {
        *state = RustState::default();
    }
    fn resolve(&self, cx: &Context<'_>, span: &SymbolSpan) -> ResolutionOutcome {
        let import = span.import_ref().unwrap();
        if import.data::<RustImportData>() == Some(&RustImportData::File) {
            let raw = &import.specifier;
            let mut result = ImportResolution::default();
            if let Some(file) =
                ael_ast::normalize_rel_path(ael_ast::dir_of(&span.file), &raw.replace('\\', "/"))
                && cx.files.has_indexed(&file)
            {
                result.add(ael_ast::model::ImportDestination::File(file), None);
                return result.into();
            }
            return incomplete_external(result);
        }
        let (result, incomplete) = resolve::resolve_request(cx, span, import.specifier.as_str());
        if incomplete || (!result.external.is_empty() && cx.cargo_package(&span.file).is_err()) {
            return incomplete_external(result);
        }
        result.into()
    }

    fn resolve_for_scan(&self, cx: &Context<'_>, span: &SymbolSpan) -> ResolutionOutcome {
        let mut outcome = self.resolve(cx, span);
        let resolution = &mut outcome.resolution;
        if !resolution.external.is_empty()
            && let Some(path) = import_path(span)
            && resolve::is_local_name(cx, span, path)
        {
            resolution.external.clear();
        }
        outcome
    }
}

// A failed package lookup cannot invalidate independently resolved local selections.
fn incomplete_external(mut resolution: ImportResolution) -> ResolutionOutcome {
    resolution.external.clear();
    ResolutionOutcome {
        resolution,
        issues: vec![ResolutionIssue::Unresolved { hint: None }],
    }
}
/// Cargo target classification for a Rust source file so `lib.rs` and `main.rs` within the same
/// package never cross-resolve `crate::` re-exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum RustTargetScope {
    Lib,
    Bin,
    Shared,
}

impl RustTargetScope {
    fn for_file(file: &str) -> Self {
        if file == "src/main.rs" || file.ends_with("/src/main.rs") {
            Self::Bin
        } else if file == "src/lib.rs" || file.ends_with("/src/lib.rs") {
            Self::Lib
        } else {
            Self::Shared
        }
    }
}

/// Indexed Rust `use` binding (private alias or `pub use` re-export) stored lazily for
/// order-independent resolution against the completed [`ael_ast::SymbolIndex`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct RustBindingEntry {
    target_scope: RustTargetScope,
    source_module: String,
    raw_target: String,
    from_file: String,
    line: usize,
    is_reexport: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RustFileRouting {
    file_module: String,
    file_idents: BTreeSet<String>,
    root_mod_decls: BTreeSet<String>,
    inline_modules: Vec<(String, String)>,
    declarations: Vec<(String, String)>,
    bindings: Vec<(String, String, RustBindingEntry)>,
}

#[derive(Default)]
struct RustRouting {
    bindings: BTreeMap<String, BTreeMap<String, Vec<RustBindingEntry>>>,
    files_by_module: BTreeMap<String, BTreeSet<String>>,
    routing_modules: BTreeSet<String>,
    crate_roots: BTreeSet<(String, String)>,
    has_lib_root: BTreeSet<String>,
    root_mod_decls: BTreeMap<(String, RustTargetScope), BTreeSet<String>>,
    inline_modules: BTreeSet<(String, String)>,
    routing_decls: BTreeMap<(String, String), BTreeSet<RustTargetScope>>,
}

impl RustRouting {
    // Slot path order keeps cfg alternatives and ignored barrels deterministic.
    fn build(index: &Context<'_>) -> Self {
        let mut routes = Self::default();
        for (file, tier, facts) in index.slot_files() {
            let module = &facts.file_module;
            if tier == Tier::Production {
                routes
                    .files_by_module
                    .entry(module.clone())
                    .or_default()
                    .insert(file.to_owned());
            }
            if module.is_empty() {
                continue;
            }
            let scope = RustTargetScope::for_file(file);
            let root = rust_crate_root(module);
            if scope == RustTargetScope::Lib {
                routes.has_lib_root.insert(root.to_owned());
            }
            if !facts.root_mod_decls.is_empty() {
                routes
                    .root_mod_decls
                    .entry((root.to_owned(), scope))
                    .or_default()
                    .extend(facts.root_mod_decls.iter().cloned());
            }
            if let Some((name, root)) = workspace_crate_ident_and_root(module) {
                routes.crate_roots.insert((name, root.to_owned()));
            }
            let logical = logical_rust_module_key(module);
            for prefix in std::iter::successors(Some(logical.as_str()), |p| {
                p.rsplit_once("::").map(|(parent, _)| parent)
            }) {
                if prefix.is_empty() || !routes.routing_modules.insert(prefix.to_owned()) {
                    break;
                }
            }
            routes
                .inline_modules
                .extend(facts.inline_modules.iter().cloned());
            for key in &facts.declarations {
                routes
                    .routing_decls
                    .entry(key.clone())
                    .or_default()
                    .insert(scope);
            }
            for (module, name, entry) in &facts.bindings {
                let names = routes.bindings.entry(module.clone()).or_default();
                names.entry(name.clone()).or_default().push(entry.clone());
            }
        }
        routes
    }
}

#[derive(Debug, Clone, Default)]
struct RustCrates {
    by_dir: BTreeMap<String, String>,
    by_ident: BTreeMap<String, Vec<String>>,
    lib_files: BTreeMap<String, String>,
    /// Logical library root to the physical module prefix of its sibling files.
    custom: BTreeMap<String, String>,
}

impl RustCrates {
    fn build(index: &ResolveCx<'_, RustLang>) -> Self {
        let mut crates = Self::default();
        for (dir, manifest) in &index.models.get::<CargoModel>().data.cargo_manifests {
            let Some(pkg) = &manifest.package else {
                continue;
            };
            let default = ael_ast::normalize_rel_path(dir, "src/lib.rs").unwrap();
            let file = pkg.lib_path.as_ref().unwrap_or(&default);
            if !index.has_slot_file(file) {
                continue;
            }
            let module = rust_module(Path::new(file));
            let root = logical_rust_module_key(&module);
            if file != &default {
                let parent = Path::new(file).parent().unwrap();
                let prefix = if parent.as_os_str().is_empty() {
                    String::new()
                } else {
                    format!("{}::", rust_module(&parent.join("mod.rs")))
                };
                crates.custom.insert(root.clone(), prefix);
            }
            crates.register(index, dir, &pkg.lib_ident, &root, file);
        }
        // Preserve directory-based discovery for sources without a usable package declaration.
        for (fallback, root) in &index.routing().crate_roots {
            let dir = root.strip_suffix("::src").unwrap().replace("::", "/");
            if index
                .models
                .get::<CargoModel>()
                .data
                .cargo_manifests
                .get(&dir)
                .is_none_or(|m| m.package.is_none())
            {
                crates.register(index, &dir, fallback, root, &format!("{dir}/src/lib.rs"));
            }
        }
        crates
    }

    fn register(
        &mut self,
        index: &ResolveCx<'_, RustLang>,
        dir: &str,
        ident: &str,
        root: &str,
        file: &str,
    ) {
        self.by_ident
            .entry(ident.to_owned())
            .or_default()
            .push(root.to_owned());
        self.by_dir.insert(dir.to_owned(), root.to_owned());
        if index.files.contains_production(file) {
            self.lib_files.insert(root.to_owned(), file.to_owned());
        }
    }
}

#[derive(Default)]
struct RustImport<'a> {
    pub local: BTreeSet<&'a str>,
    pub external: BTreeSet<&'a str>,
    pub incomplete: bool,
}
impl RustFileRouting {
    fn extract(
        norm: &str,
        root: tree_sitter::Node<'_>,
        source: &[u8],
        spans: &[SymbolSpan],
    ) -> Self {
        let mut facts = Self {
            file_module: rust_module(Path::new(norm)),
            ..Self::default()
        };
        let target_scope = RustTargetScope::for_file(norm);
        if target_scope != RustTargetScope::Shared {
            facts.root_mod_decls = extract_rust_external_mod_decls(root, source);
        }
        if spans
            .iter()
            .filter_map(import_path)
            .any(|p| p.ends_with("::*"))
        {
            facts.file_idents = extract_rust_used_idents(root, source);
        }
        for span in spans {
            if span.as_decl().is_some() && !span.qualified.contains("::") {
                let logical_owner = logical_rust_module_key(&span.module_path);
                facts.declarations.push((logical_owner, span.name.clone()));
            }
            if span.is_module() && span.qualified != facts.file_module {
                let logical_mod = logical_rust_module_key(&span.qualified);
                if let Some((parent, child)) = logical_mod.rsplit_once("::") {
                    facts
                        .inline_modules
                        .push((parent.to_owned(), child.to_owned()));
                }
            }
            let Some(binding) = span.import_binding() else {
                continue;
            };
            let (Some(raw_target), Some(local_name)) =
                (import_path(span), binding.local_name.as_deref())
            else {
                continue;
            };
            let logical_owner = logical_rust_module_key(&span.module_path);
            let entry = RustBindingEntry {
                target_scope,
                source_module: span.module_path.clone(),
                raw_target: raw_target.to_owned(),
                from_file: norm.to_string(),
                line: span.start_line(),
                is_reexport: binding.is_reexport,
            };
            facts
                .bindings
                .push((logical_owner, local_name.to_owned(), entry));
        }
        facts
    }
}
#[derive(Clone, Default)]
pub struct RustState {
    routing: OnceLock<std::sync::Arc<RustRouting>>,
    rust_crates: OnceLock<RustCrates>,
}

trait RustCxExt {
    fn routing(&self) -> &RustRouting;
    fn cargo_package(&self, file: &str) -> Result<Option<(&str, &CargoPackageDecl)>, &str>;
    fn rust_crates(&self) -> &RustCrates;
    fn rust_custom_prefix(&self, root: &str) -> Option<&str>;
    fn rust_root_for_file<'a>(&'a self, file: &str, module: &'a str) -> &'a str;
    fn rust_import<'a>(&'a self, file: &str, ident: &'a str) -> RustImport<'a>;
    fn rust_effective_target_scope(&self, file: &str) -> RustTargetScope;
}

impl RustCxExt for ResolveCx<'_, RustLang> {
    fn routing(&self) -> &RustRouting {
        self.routing
            .get_or_init(|| std::sync::Arc::new(RustRouting::build(self)))
    }

    fn cargo_package(&self, file: &str) -> Result<Option<(&str, &CargoPackageDecl)>, &str> {
        let cargo = &self.models.get::<CargoModel>().data;
        for dir in enclosing_dirs(file) {
            if let Some(reason) = cargo.cargo_manifest_errors.get(dir) {
                return Err(reason);
            }
            if let Some((dir, manifest)) = cargo.cargo_manifests.get_key_value(dir)
                && let Some(package) = &manifest.package
            {
                return Ok(Some((dir, package)));
            }
        }
        Ok(None)
    }

    fn rust_crates(&self) -> &RustCrates {
        self.rust_crates.get_or_init(|| RustCrates::build(self))
    }

    fn rust_custom_prefix(&self, root: &str) -> Option<&str> {
        self.rust_crates().custom.get(root).map(String::as_str)
    }

    fn rust_root_for_file<'a>(&'a self, file: &str, module: &'a str) -> &'a str {
        if let Ok(Some((dir, pkg))) = self.cargo_package(file)
            && let Some(entry) = &pkg.lib_path
            && let Some(root) = self.rust_crates().by_dir.get(dir)
            && self.rust_crates().custom.contains_key(root)
            && Path::new(file).starts_with(Path::new(entry).parent().unwrap())
            && RustTargetScope::for_file(file) != RustTargetScope::Bin
        {
            return root;
        }
        rust_crate_root(module)
    }

    /// Explicit dependencies are authoritative even if their target is absent from the index.
    fn rust_import<'a>(&'a self, file: &str, ident: &'a str) -> RustImport<'a> {
        use self::CargoDepTarget::{External, LocalPath, Workspace};
        let crates = self.rust_crates();
        let mut routes = RustImport::default();
        let Ok(package) = self.cargo_package(file) else {
            return RustImport {
                incomplete: true,
                ..Default::default()
            };
        };
        if let Some((dir, pkg)) = package {
            let build = Path::new(file)
                .strip_prefix(dir)
                .is_ok_and(|path| path == Path::new("build.rs"));
            let cargo = &self.models.get::<CargoModel>().data;
            let workspace = cargo.workspace(dir);
            let mut declared = false;
            for dep in &pkg.dependencies {
                if build != (dep.kind == CargoDepKind::Build) {
                    continue;
                }
                let target = dep.target.resolve(workspace).ok();
                let renamed = matches!(dep.target, Workspace { renamed: true, .. });
                let mut effective = dep.import_ident.as_str();
                if let Some(LocalPath { dir, package }) = target
                    && let Some(library) = cargo.package(dir)
                {
                    // Neither an overridden key nor a renamed library can fall through
                    // to an unrelated package with the same global identifier.
                    declared |= library.lib_ident == ident;
                    if !renamed && package.is_none() {
                        effective = &library.lib_ident;
                    }
                }
                declared |= dep.import_ident == ident;
                if effective != ident {
                    continue;
                }
                match target {
                    Some(LocalPath { dir, .. }) => routes
                        .local
                        .extend(crates.by_dir.get(dir).map(String::as_str)),
                    Some(External { package_name }) => {
                        routes.external.insert(package_name);
                    }
                    None => {
                        routes.incomplete |= workspace.is_none()
                            && nearest_in_dir(&cargo.cargo_manifest_errors, dir).is_some();
                    }
                    Some(Workspace { .. }) => {}
                }
            }
            if declared {
                return routes;
            }
            if pkg.lib_ident == ident {
                routes
                    .local
                    .extend(crates.by_dir.get(dir).map(String::as_str));
                return routes;
            }
        }
        if let Some(roots) = crates.by_ident.get(ident) {
            routes.local.extend(roots.iter().map(String::as_str));
        } else {
            routes.external.insert(ident);
        }
        routes
    }

    /// Effective Cargo target scope for a Rust source file, using `mod <name>;` declarations in
    /// `lib.rs` / `main.rs` so a binary-only submodule (`mod worker;` in `main.rs`) resolves
    /// `crate::` against `main.rs` rather than a sibling `lib.rs`.
    fn rust_effective_target_scope(&self, file: &str) -> RustTargetScope {
        let base = RustTargetScope::for_file(file);
        if base != RustTargetScope::Shared {
            return base;
        }
        let file_mod = rust_module(Path::new(file));
        let crate_root = rust_crate_root(&file_mod);
        let logical = logical_rust_module_key(&file_mod);
        let Some(top_child) = logical
            .strip_prefix(crate_root)
            .and_then(|s| s.strip_prefix("::"))
            .and_then(|s| s.split("::").next())
        else {
            return RustTargetScope::Shared;
        };
        let declares = |scope| {
            self.routing()
                .root_mod_decls
                .get(&(crate_root.to_owned(), scope))
                .is_some_and(|decls| decls.contains(top_child))
        };
        let in_lib = declares(RustTargetScope::Lib);
        let in_bin = declares(RustTargetScope::Bin);
        match (in_lib, in_bin) {
            (true, false) => RustTargetScope::Lib,
            (false, true) => RustTargetScope::Bin,
            _ => RustTargetScope::Shared,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{CargoDepTarget, cargo::parse_cargo_manifest};

    #[test]
    fn cargo_workspace_paths_cannot_escape_the_declaring_snapshot() {
        for path in ["../../other", "/other", "C:/other", r"..\..\other"] {
            let source = format!(
                "[workspace.dependencies]\nclient = {{ package = 'api', path = '{path}' }}"
            );
            let manifest = parse_cargo_manifest("nested", source.as_bytes()).unwrap();
            assert_eq!(
                manifest.workspace.unwrap().dependencies["client"],
                CargoDepTarget::External {
                    package_name: "api".into()
                },
                "{path}"
            );
        }
    }
}
