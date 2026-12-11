//! Python (`*.py`) Tree-sitter query adapter and module import resolver.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::OnceLock;

use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

use crate::index::{ImportResolveCtx, SymbolIndex};
use crate::langs::LanguageSpec;
use crate::model::{
    DeclKind, ExternalImport, ImportDestination, ImportRef, ImportResolution, LabelSpan,
    LanguageId, LineSpan, PythonImport, ResolvedImportTarget, SymbolDetails, SymbolSpan,
};
use crate::paths::dir_of;
use crate::query::{
    DeclSpec, SpanBuilder, compile_query, extract_comment_labels_from_tree,
    find_first_descendant_text, node_header_before_trim, normalize_whitespace, parse_tree,
    path_is_test_or_bench, path_module_parts,
};

const SYMBOLS_SCM: &str = include_str!("../../queries/python/symbols.scm");
static QUERY: OnceLock<Query> = OnceLock::new();

/// Tree-sitter language adapter for Python (`*.py`).
#[derive(Debug, Default, Clone, Copy)]
pub struct PythonLang;

impl PythonLang {
    fn query(&self) -> &'static Query {
        QUERY.get_or_init(|| compile_query(&tree_sitter_python::LANGUAGE.into(), SYMBOLS_SCM))
    }

    pub(crate) fn extract_indexed(
        path: &Path,
        source: &str,
    ) -> (Vec<SymbolSpan>, Vec<LabelSpan>, PythonModule) {
        let lang = PythonLang;
        let Some(tree) = parse_tree(&lang.ts_language(path), source) else {
            return Default::default();
        };
        let (symbols, module) = lang.extract_module(path, source, &tree);
        let labels = extract_comment_labels_from_tree(
            tree.root_node(),
            path,
            source,
            lang.comment_node_kinds(),
        );
        (symbols, labels, module)
    }

    fn extract_module(
        &self,
        path: &Path,
        source: &str,
        tree: &Tree,
    ) -> (Vec<SymbolSpan>, PythonModule) {
        let mut module = PythonModule::default();
        let mut out = SpanBuilder::new(path, python_module(path), source);

        let path_is_test = path_is_test_or_bench(path);
        let query = self.query();
        let src = source.as_bytes();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), src);
        let mut variants = Vec::new();

        while let Some(m) = matches.next() {
            let mut item_node: Option<(&str, Node<'_>)> = None;
            let mut name_node: Option<Node<'_>> = None;

            for cap in m.captures {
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
                "function" => {
                    let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                        continue;
                    };
                    let container = unwrap_decorated(node);
                    let Some((scope, branch)) = binding_scope(container) else {
                        continue;
                    };
                    let sig = node_header_before_trim(
                        node,
                        src,
                        node.child_by_field_name("body"),
                        &[':'],
                    );
                    let qualified = match scope {
                        Scope::Module => {
                            module.bind(node, name, None);
                            out.push_decl(
                                DeclSpec::new(node, DeclKind::Function, name)
                                    .public(!name.starts_with('_') && !path_is_test)
                                    .test(name.starts_with("test_"))
                                    .signature(sig),
                            );
                            name.to_owned()
                        }
                        Scope::Class(class) => {
                            let Some(classes) = class_path(class, src) else {
                                continue;
                            };
                            let class_public = !path_is_test
                                && classes.iter().all(|class| !class.starts_with('_'));
                            let qualified = format!("{}::{name}", classes.join("::"));
                            out.push_decl(
                                DeclSpec::new(node, DeclKind::Method, name)
                                    .qualified(qualified.clone())
                                    .public(class_public && !name.starts_with('_'))
                                    .test(
                                        name.starts_with("test_")
                                            && (path_is_test || is_test_class(class, src)),
                                    )
                                    .signature(sig),
                            );
                            qualified
                        }
                    };
                    variants.push(Variant::new(node, container, name, qualified, branch, src));
                }
                "class" => {
                    let container = unwrap_decorated(node);
                    let Some((scope, branch)) = binding_scope(container) else {
                        continue;
                    };
                    let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                        continue;
                    };
                    let (qualified, public) = match scope {
                        Scope::Module => {
                            module.bind(node, name, None);
                            (name.to_owned(), !name.starts_with('_') && !path_is_test)
                        }
                        Scope::Class(outer) => {
                            let Some(classes) = class_path(outer, src) else {
                                continue;
                            };
                            let public = !path_is_test
                                && classes.iter().all(|class| !class.starts_with('_'))
                                && !name.starts_with('_');
                            (format!("{}::{name}", classes.join("::")), public)
                        }
                    };
                    let sig = node_header_before_trim(
                        node,
                        src,
                        node.child_by_field_name("body"),
                        &[':'],
                    );
                    out.push_decl(
                        DeclSpec::new(node, class_kind(node, src), name)
                            .qualified(qualified.clone())
                            .public(public)
                            .signature(sig),
                    );
                    variants.push(Variant::new(node, container, name, qualified, branch, src));
                }
                "type_alias" => {
                    if !node.parent().is_some_and(|p| p.kind() == "module") {
                        continue;
                    }
                    if let Some(left) = node.child_by_field_name("left")
                        && let Some(name) = find_first_descendant_text(left, "identifier", src)
                    {
                        module.bind(node, name, None);
                        let sig = node.utf8_text(src).ok().map(normalize_whitespace);
                        out.push_decl(
                            DeclSpec::new(node, DeclKind::TypeAlias, name)
                                .public(!name.starts_with('_') && !path_is_test)
                                .signature(sig),
                        );
                    }
                }
                "assignment" => {
                    if !node.parent().is_some_and(|p| p.kind() == "module") {
                        continue;
                    }
                    if let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) {
                        module.bind(node, name, None);
                        if name == "__all__" {
                            module.all = python_export_list(node, src);
                        }
                        let kind = if is_python_const_name(name) {
                            DeclKind::Const
                        } else {
                            DeclKind::Static
                        };
                        let sig = node
                            .utf8_text(src)
                            .ok()
                            .and_then(|t| t.lines().next())
                            .map(normalize_whitespace);
                        out.push_decl(
                            DeclSpec::new(node, kind, name)
                                .public(!name.starts_with('_') && !path_is_test)
                                .signature(sig),
                        );
                    }
                }
                "import" | "import_from" => {
                    if is_type_checking_only(node, src) {
                        module.type_only.insert(node.start_position().row + 1);
                    }
                    if tag == "import" {
                        extract_python_import(node, &mut out, &mut module);
                    } else {
                        extract_python_from(node, &mut out, &mut module);
                    }
                }
                _ => {}
            }
        }

        module.bindings.sort_by_key(|binding| binding.position);
        module.collect_attributes(tree.root_node(), src);
        let mut spans = out.finish();
        merge_variants(&mut spans, variants);
        (spans, module)
    }
}

impl LanguageSpec for PythonLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::Python
    }

    fn ts_language(&self, _path: &Path) -> Language {
        tree_sitter_python::LANGUAGE.into()
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        self.extract_module(path, source, tree).0
    }

    fn resolve_import(&self, ctx: &ImportResolveCtx<'_>, import: &ImportRef) -> Vec<String> {
        self.resolve_import_detailed(ctx, import)
            .into_iter()
            .map(|hit| hit.file)
            .collect()
    }

    fn resolve_import_detailed(
        &self,
        ctx: &ImportResolveCtx<'_>,
        import: &ImportRef,
    ) -> Vec<ResolvedImportTarget> {
        let ImportRef::PythonModule(module) = import else {
            return Vec::new();
        };
        resolve_request(ctx, module, Selection::Module, &Uses::new()).files
    }
}

fn python_module(path: &Path) -> String {
    let mut parts = path_module_parts(path, &["py"]);
    let stem = parts.pop().unwrap_or_default();
    if parts.is_empty() || stem != "__init__" {
        parts.push(stem);
    }
    parts.join("::")
}

fn unwrap_decorated(node: Node<'_>) -> Node<'_> {
    node.parent()
        .filter(|p| p.kind() == "decorated_definition")
        .unwrap_or(node)
}

/// Where a `def` or `class` binds its name.
#[derive(Clone, Copy)]
enum Scope<'a> {
    Module,
    /// The body of this `class_definition`.
    Class(Node<'a>),
}

/// The scope a decorated-or-plain definition binds in, and the outermost `if`, `try` or `with`
/// statement it sits in below that scope. Those bodies bind in the enclosing scope; function and
/// loop bodies are not indexed.
fn binding_scope(container: Node<'_>) -> Option<(Scope<'_>, Option<Node<'_>>)> {
    let mut node = container;
    let mut branch = None;
    loop {
        let parent = node.parent()?;
        match parent.kind() {
            "module" => return Some((Scope::Module, branch)),
            "block" => {
                let owner = parent.parent()?;
                match owner.kind() {
                    "class_definition" => return Some((Scope::Class(owner), branch)),
                    "if_statement" | "try_statement" | "with_statement" => {
                        branch = Some(owner);
                        node = owner;
                    }
                    "elif_clause"
                    | "else_clause"
                    | "except_clause"
                    | "except_group_clause"
                    | "finally_clause" => node = owner,
                    _ => return None,
                }
            }
            // A clause's statement, such as the `if` holding an `else:`.
            "if_statement" | "try_statement" => {
                branch = Some(parent);
                node = parent;
            }
            _ => return None,
        }
    }
}

/// The kind a class declares by its bases: an `Enum` subclass is an enum and a `Protocol`
/// subclass an interface. Other classes, dataclasses included, are classes.
fn class_kind(class: Node<'_>, src: &[u8]) -> DeclKind {
    let Some(bases) = class.child_by_field_name("superclasses") else {
        return DeclKind::Class;
    };
    let mut cursor = bases.walk();
    let names: Vec<&str> = bases
        .named_children(&mut cursor)
        .filter(|base| base.kind() != "keyword_argument")
        .filter_map(|base| base.utf8_text(src).ok())
        .map(|base| {
            let base = base.split('[').next().unwrap_or(base);
            base.rsplit('.').next().unwrap_or(base)
        })
        .collect();
    if names.iter().any(|name| {
        matches!(
            *name,
            "Enum" | "IntEnum" | "StrEnum" | "Flag" | "IntFlag" | "ReprEnum"
        )
    }) {
        DeclKind::Enum
    } else if names.contains(&"Protocol") {
        DeclKind::Interface
    } else {
        DeclKind::Class
    }
}

/// Whether a class holds tests by its name (`TestApp`, `AppTests`, `AppTestCase`,
/// `AppTestSuite`) or by inheriting a `…TestCase`. Outside test files, a `test_*` method is a test
/// only in such a class: `Flask.test_client` is API, `VectorStoreIntegrationTests.test_add` is not.
fn is_test_class(class: Node<'_>, src: &[u8]) -> bool {
    let Some(name) = class
        .child_by_field_name("name")
        .and_then(|name| name.utf8_text(src).ok())
    else {
        return false;
    };
    let named_like_tests = name.starts_with("Test")
        || ["Test", "Tests", "TestCase", "TestSuite"]
            .iter()
            .any(|suffix| name.ends_with(suffix));
    named_like_tests
        || class
            .child_by_field_name("superclasses")
            .is_some_and(|bases| {
                let mut cursor = bases.walk();
                bases
                    .named_children(&mut cursor)
                    .filter_map(|base| base.utf8_text(src).ok())
                    .any(|base| base.ends_with("TestCase"))
            })
}

/// The names of `class` and the classes enclosing it, outermost first, when every one of them
/// binds in the module or in its enclosing class.
fn class_path<'a>(class: Node<'_>, src: &'a [u8]) -> Option<Vec<&'a str>> {
    let name = class
        .child_by_field_name("name")
        .and_then(|name| name.utf8_text(src).ok())?;
    let mut path = match binding_scope(unwrap_decorated(class))?.0 {
        Scope::Module => Vec::new(),
        Scope::Class(outer) => class_path(outer, src)?,
    };
    path.push(name);
    Some(path)
}

/// One definition of a name, kept so repeated definitions of the name can become one symbol.
struct Variant {
    qualified: String,
    start: usize,
    /// Decorated `@overload`.
    overload: bool,
    /// Decorated `@property`.
    property: bool,
    /// Decorated `@name.setter`, `@name.getter` or `@name.deleter`.
    accessor: bool,
    /// Start byte of the outermost `if`, `try` or `with` statement holding the definition.
    branch: Option<usize>,
}

impl Variant {
    fn new(
        node: Node<'_>,
        container: Node<'_>,
        name: &str,
        qualified: String,
        branch: Option<Node<'_>>,
        src: &[u8],
    ) -> Self {
        let mut decorators = Vec::new();
        if container != node {
            let mut cursor = container.walk();
            decorators.extend(
                container
                    .named_children(&mut cursor)
                    .filter(|child| child.kind() == "decorator")
                    .filter_map(|child| child.named_child(0)?.utf8_text(src).ok()),
            );
        }
        let ends_with = |decorator: &&str, suffix: &str| {
            *decorator == suffix || decorator.ends_with(&format!(".{suffix}"))
        };
        Self {
            qualified,
            start: node.start_position().row + 1,
            overload: decorators.iter().any(|d| ends_with(d, "overload")),
            property: decorators.iter().any(|d| ends_with(d, "property")),
            accessor: decorators.iter().any(|d| {
                ["setter", "getter", "deleter"]
                    .iter()
                    .any(|accessor| *d == format!("{name}.{accessor}"))
            }),
            branch: branch.map(|node| node.start_byte()),
        }
    }
}

/// Make each name that is defined more than once in one scope a single symbol when the
/// definitions belong together: `@overload` stubs and their implementation, a property and its
/// accessors, or definitions in the branches of one `if` or `try` statement. The symbol spans
/// all of them, its signature is the implementation's (or the first definition's), and its body
/// hash covers every definition. Other repeated definitions stay separate.
fn merge_variants(spans: &mut Vec<SymbolSpan>, variants: Vec<Variant>) {
    let mut groups: BTreeMap<&str, Vec<&Variant>> = BTreeMap::new();
    for variant in &variants {
        groups.entry(&variant.qualified).or_default().push(variant);
    }
    for (qualified, mut group) in groups {
        if group.len() < 2 {
            continue;
        }
        group.sort_by_key(|variant| variant.start);
        let (last, init) = group.split_last().expect("two or more definitions");
        let overloads = init.iter().all(|variant| variant.overload);
        let property = group[0].property && group[1..].iter().all(|variant| variant.accessor);
        let branch = group[0].branch;
        let branches = branch.is_some() && group.iter().all(|variant| variant.branch == branch);
        if !(overloads || property || branches) {
            continue;
        }
        let starts: BTreeSet<usize> = group.iter().map(|variant| variant.start).collect();
        let is_member = |span: &SymbolSpan| {
            span.qualified == qualified
                && span.as_decl().is_some()
                && starts.contains(&span.start_line())
        };
        let members: Vec<SymbolSpan> = spans
            .iter()
            .filter(|span| is_member(span))
            .cloned()
            .collect();
        if members.len() != group.len() {
            continue;
        }
        spans.retain(|span| !is_member(span));
        let signature_from = if overloads && !property && !branches {
            members.iter().find(|span| span.start_line() == last.start)
        } else {
            members.first()
        }
        .and_then(|span| span.signature().map(str::to_owned));
        let mut hasher = blake3::Hasher::new();
        for member in &members {
            hasher.update(member.body_hash().unwrap_or_default().as_bytes());
        }
        let mut merged = members[0].clone();
        merged.span = LineSpan::new(
            members[0].start_line(),
            members.iter().map(SymbolSpan::end_line).max().unwrap_or(0),
        );
        if let SymbolDetails::Decl(decl) = &mut merged.details {
            decl.signature = signature_from;
            decl.body_hash = Some(hasher.finalize().to_hex().to_string());
        }
        spans.push(merged);
    }
    spans.sort_by_key(SymbolSpan::start_line);
}

fn is_python_const_name(name: &str) -> bool {
    let trimmed = name.trim_matches('_');
    !trimmed.is_empty()
        && trimmed.chars().any(|c| c.is_ascii_uppercase())
        && !trimmed.chars().any(|c| c.is_ascii_lowercase())
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PythonModule {
    bindings: Vec<PythonBinding>,
    all: Option<BTreeSet<String>>,
    // The public import ref identifies the source module. Named requests also need the
    // requested member, which is independent of the local alias and the source path.
    members: BTreeMap<usize, BTreeMap<String, Selection>>,
    /// The local name each import statement binds, keyed like `members`.
    locals: BTreeMap<usize, BTreeMap<String, LocalName>>,
    /// Attribute paths read from imported local names: `cli.AppGroup()` records `["AppGroup"]`
    /// under `cli`.
    attributes: BTreeMap<String, Uses>,
    /// Lines of imports that only run for type checkers, under `if TYPE_CHECKING:`.
    type_only: BTreeSet<usize>,
}

/// Whether `node` sits in the body of an `if TYPE_CHECKING:` (or `if typing.TYPE_CHECKING:`)
/// block. Its `else` and `elif` branches run.
fn is_type_checking_only(node: Node<'_>, src: &[u8]) -> bool {
    let mut child = node;
    while let Some(parent) = child.parent() {
        if parent.kind() == "if_statement"
            && parent.child_by_field_name("consequence") == Some(child)
            && let Some(condition) = parent
                .child_by_field_name("condition")
                .and_then(|condition| condition.utf8_text(src).ok())
            && (condition == "TYPE_CHECKING" || condition.ends_with(".TYPE_CHECKING"))
        {
            return true;
        }
        child = parent;
    }
    false
}

/// The name an import binds in the importing file, and the dotted path that the name reaches
/// the imported module through: `import a.b.c` binds `a` and reaches the module as `a.b.c`.
#[derive(Debug, Clone)]
struct LocalName {
    name: String,
    through: Vec<String>,
}

/// Attribute paths read from an imported module object.
type Uses = BTreeSet<Vec<String>>;

/// The attribute paths that continue after `name` within `uses`.
fn uses_after(uses: &Uses, name: &str) -> Uses {
    uses.iter()
        .filter_map(|path| match path.split_first() {
            Some((head, rest)) if head == name && !rest.is_empty() => Some(rest.to_vec()),
            _ => None,
        })
        .collect()
}

impl PythonModule {
    fn bind(&mut self, node: Node<'_>, name: &str, source: Option<(PythonImport, Selection)>) {
        self.bindings.push(PythonBinding {
            name: name.to_owned(),
            position: node.start_byte(),
            line: node.start_position().row + 1,
            source,
        });
    }

    fn exports(&self, name: &str) -> bool {
        self.all
            .as_ref()
            .map_or_else(|| !name.starts_with('_'), |all| all.contains(name))
    }

    /// The attribute paths the importing file reads from the module bound by one import span.
    fn uses_of(&self, line: usize, name: &str) -> Uses {
        let Some(local) = self.locals.get(&line).and_then(|locals| locals.get(name)) else {
            return Uses::new();
        };
        self.attributes
            .get(&local.name)
            .into_iter()
            .flatten()
            .filter_map(|path| path.strip_prefix(local.through.as_slice()))
            .filter(|rest| !rest.is_empty())
            .map(<[String]>::to_vec)
            .collect()
    }

    /// Record every attribute path read from a name that an import binds.
    fn collect_attributes(&mut self, root: Node<'_>, src: &[u8]) {
        let names: BTreeSet<&str> = self
            .locals
            .values()
            .flat_map(BTreeMap::values)
            .map(|local| local.name.as_str())
            .collect();
        if names.is_empty() {
            return;
        }
        let mut attributes: BTreeMap<String, Uses> = BTreeMap::new();
        let mut cursor = root.walk();
        let mut descend = true;
        loop {
            let node = cursor.node();
            if descend
                && node.kind() == "identifier"
                && let Ok(name) = node.utf8_text(src)
                && names.contains(name)
            {
                let mut path = Vec::new();
                let mut object = node;
                while let Some(parent) = object.parent()
                    && parent.kind() == "attribute"
                    && parent.child_by_field_name("object") == Some(object)
                    && let Some(attr) = parent
                        .child_by_field_name("attribute")
                        .and_then(|attr| attr.utf8_text(src).ok())
                {
                    path.push(attr.to_owned());
                    object = parent;
                }
                if !path.is_empty() {
                    attributes.entry(name.to_owned()).or_default().insert(path);
                }
            }
            if descend && cursor.goto_first_child() {
                continue;
            }
            if cursor.goto_next_sibling() {
                descend = true;
                continue;
            }
            if !cursor.goto_parent() {
                break;
            }
            descend = false;
        }
        self.attributes = attributes;
    }
}

#[derive(Debug, Clone)]
struct PythonBinding {
    name: String,
    position: usize,
    line: usize,
    source: Option<(PythonImport, Selection)>,
}

fn python_export_list(node: Node<'_>, src: &[u8]) -> Option<BTreeSet<String>> {
    let list = node.named_child(0)?.child_by_field_name("right")?;
    if !matches!(list.kind(), "list" | "tuple") {
        return None;
    }
    let mut cursor = list.walk();
    list.named_children(&mut cursor)
        .filter(|child| child.kind() != "comment")
        .map(|child| {
            let content = child.named_child(1)?;
            if child.kind() != "string" || content.kind() != "string_content" {
                return None;
            }
            content.utf8_text(src).ok().map(str::to_owned)
        })
        .collect()
}

fn dotted_path(node: Node<'_>, src: &[u8]) -> String {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| child.kind() == "identifier")
        .filter_map(|child| child.utf8_text(src).ok())
        .collect::<Vec<_>>()
        .join("/")
}

fn import_name(node: Node<'_>) -> Node<'_> {
    node.child_by_field_name("name").unwrap_or(node)
}

fn extract_python_import(node: Node<'_>, out: &mut SpanBuilder<'_>, module: &mut PythonModule) {
    let src = out.source();
    let mut cursor = node.walk();
    for child in node.children_by_field_name("name", &mut cursor) {
        let path = dotted_path(import_name(child), src);
        if path.is_empty() {
            continue;
        }
        let target = PythonImport::Absolute { path: path.clone() };
        let alias = child
            .child_by_field_name("alias")
            .and_then(|alias| alias.utf8_text(src).ok());
        let root = path.split('/').next().unwrap();
        module
            .locals
            .entry(node.start_position().row + 1)
            .or_default()
            .insert(
                path.clone(),
                LocalName {
                    name: alias.unwrap_or(root).to_owned(),
                    through: if alias.is_some() {
                        Vec::new()
                    } else {
                        path.split('/').skip(1).map(str::to_owned).collect()
                    },
                },
            );
        if node
            .parent()
            .is_some_and(|parent| parent.kind() == "module")
        {
            let source = alias.map_or_else(
                || PythonImport::Absolute {
                    path: root.to_owned(),
                },
                |_| target.clone(),
            );
            module.bind(
                child,
                alias.unwrap_or(root),
                Some((source, Selection::Module)),
            );
        }
        out.push_import(node, path, ImportRef::PythonModule(target));
    }
}

fn extract_python_from(node: Node<'_>, out: &mut SpanBuilder<'_>, module: &mut PythonModule) {
    let src = out.source();
    let Some(source) = node.child_by_field_name("module_name") else {
        return;
    };
    let (display, target) = if source.kind() == "relative_import" {
        let Some(prefix) = source
            .named_child(0)
            .and_then(|child| child.utf8_text(src).ok())
        else {
            return;
        };
        let Some(level) = NonZeroUsize::new(prefix.bytes().filter(|&ch| ch == b'.').count()) else {
            return;
        };
        let path = source
            .named_child(1)
            .map(|child| dotted_path(child, src))
            .unwrap_or_default();
        let display = format!("{}{path}", ".".repeat(level.get()));
        (
            display,
            PythonImport::Relative {
                level,
                module: (!path.is_empty()).then_some(path),
            },
        )
    } else {
        let path = dotted_path(source, src);
        (path.clone(), PythonImport::Absolute { path })
    };

    let mut cursor = node.walk();
    for child in node
        .named_children(&mut cursor)
        .filter(|child| *child != source)
    {
        if !matches!(
            child.kind(),
            "wildcard_import" | "dotted_name" | "aliased_import"
        ) {
            continue;
        }
        let Ok(member) = import_name(child).utf8_text(src) else {
            continue;
        };
        let selection = if member == "*" {
            Selection::Star
        } else {
            Selection::Named(member.to_owned(), Lookup::Import)
        };
        let name = format!("{display} import {member}");
        let line = node.start_position().row + 1;
        module
            .members
            .entry(line)
            .or_default()
            .insert(name.clone(), selection.clone());
        let local = child
            .child_by_field_name("alias")
            .and_then(|alias| alias.utf8_text(src).ok())
            .unwrap_or(member);
        if member != "*" {
            module.locals.entry(line).or_default().insert(
                name.clone(),
                LocalName {
                    name: local.to_owned(),
                    through: Vec::new(),
                },
            );
        }
        if node
            .parent()
            .is_some_and(|parent| parent.kind() == "module")
        {
            module.bind(child, local, Some((target.clone(), selection)));
        }
        out.push_import(node, name, ImportRef::PythonModule(target.clone()));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Selection {
    Module,
    Star,
    Named(String, Lookup),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Lookup {
    Import,
    Attribute,
}

/// The names a Python import reads: those `from m import a, b` binds, or the attributes read
/// from the module object `import m` binds. `None` when it can read any name: a star import or a
/// module object used whole.
pub(crate) fn import_names(index: &SymbolIndex, span: &SymbolSpan) -> Option<BTreeSet<String>> {
    let module = index.python_modules.get(span.file.as_str())?;
    let selection = module
        .members
        .get(&span.start_line())
        .and_then(|members| members.get(&span.name));
    match selection.unwrap_or(&Selection::Module) {
        Selection::Named(name, _) => Some(BTreeSet::from([name.clone()])),
        Selection::Module => {
            let uses = module.uses_of(span.start_line(), &span.name);
            let heads: BTreeSet<String> =
                uses.iter().filter_map(|path| path.first()).cloned().collect();
            (!heads.is_empty()).then_some(heads)
        }
        Selection::Star => None,
    }
}

pub(crate) fn resolve_span(
    ctx: &ImportResolveCtx<'_>,
    import: &PythonImport,
    span: &SymbolSpan,
) -> ImportResolution {
    let importer = ctx.index.python_modules.get(ctx.from_file);
    let selection = importer
        .and_then(|module| module.members.get(&span.start_line()))
        .and_then(|members| members.get(&span.name))
        .cloned()
        .unwrap_or(Selection::Module);
    let uses = importer
        .map(|module| module.uses_of(span.start_line(), &span.name))
        .unwrap_or_default();
    let mut resolution = resolve_request(ctx, import, selection, &uses);
    // Like TypeScript's `import type`, a type-checking import of an outside package does not
    // load it, while one of the repository's own modules still couples the two.
    if importer.is_some_and(|module| module.type_only.contains(&span.start_line())) {
        resolution.external.clear();
    }
    resolution
}

fn resolve_request(
    ctx: &ImportResolveCtx<'_>,
    import: &PythonImport,
    selection: Selection,
    uses: &Uses,
) -> ImportResolution {
    let mut resolver = PythonResolver {
        index: ctx.index,
        active: BTreeSet::new(),
        cache: BTreeMap::new(),
        cycle_cuts: 0,
        names: BTreeMap::new(),
        whole: BTreeSet::new(),
    };
    let mut resolution = ImportResolution::default();
    for (destination, hop) in resolver.follow(ctx.from_file, import, selection, uses, true) {
        if !matches!(&destination, ImportDestination::File(file) if file == ctx.from_file) {
            resolution.add(destination, hop);
        }
    }
    for target in &resolution.files {
        if !resolver.whole.contains(&target.file)
            && let Some(names) = resolver.names.remove(&target.file)
        {
            resolution.names.insert(target.file.clone(), names);
        }
    }
    resolution
}

type Targets = BTreeMap<ImportDestination, Option<(String, usize)>>;
type Request = (String, Selection, Uses);

struct PythonResolver<'a> {
    index: &'a SymbolIndex,
    active: BTreeSet<Request>,
    cache: BTreeMap<Request, Targets>,
    cycle_cuts: usize,
    /// The names read from each file reached: the definitions found there and the attributes
    /// read from it as a module.
    names: BTreeMap<String, BTreeSet<String>>,
    /// Files reached as a module that is used whole or star-imported, so any name can be read.
    whole: BTreeSet<String>,
}

impl PythonResolver<'_> {
    /// Resolve `selection` from `import`. `uses` are the attribute paths read from the module
    /// object the request binds, if it binds one.
    fn follow(
        &mut self,
        from: &str,
        import: &PythonImport,
        selection: Selection,
        uses: &Uses,
        direct: bool,
    ) -> Targets {
        if let Some(file) = find_module(self.index, from, import, None) {
            let retain =
                (direct || selection == Selection::Module) && self.index.contains_file(&file);
            if retain {
                self.read_module(&file, &selection, uses);
            }
            let mut hits = self.resolve(&file, selection, uses);
            if retain {
                hits.insert(ImportDestination::File(file), None);
            }
            hits
        } else {
            if let Selection::Named(name, Lookup::Import) = &selection
                && let Some(file) = find_module(self.index, from, import, Some(name))
            {
                return self.follow_submodule(&file, uses);
            }
            let PythonImport::Absolute { path } = import else {
                return Targets::new();
            };
            // A local parent module also shadows a fully qualified external import of its child.
            if path.rsplit_once('/').is_some_and(|(parent, _)| {
                let mut ancestors = std::iter::once(parent)
                    .chain(parent.rmatch_indices('/').map(|(end, _)| &parent[..end]));
                ancestors.any(|path| find_absolute(self.index, from, path).is_some())
            }) {
                return Targets::new();
            }
            let member = match selection {
                Selection::Named(name, Lookup::Import) => Some(name),
                _ => None,
            };
            Targets::from([(
                ImportDestination::External(ExternalImport::PythonModule {
                    path: path.clone(),
                    member,
                }),
                None,
            )])
        }
    }

    fn resolve(&mut self, file: &str, selection: Selection, uses: &Uses) -> Targets {
        let key = (file.to_owned(), selection, uses.clone());
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        let cuts = self.cycle_cuts;
        if !self.active.insert(key.clone()) {
            self.cycle_cuts += 1;
            return Targets::new();
        }
        let module = &self.index.python_modules[file];
        let mut hits = Targets::new();
        match &key.1 {
            Selection::Named(name, lookup) => {
                hits = self.resolve_member(file, module, name, *lookup, uses);
            }
            // A module that is not ignored has its own imports checked where they are written.
            // Importing it reaches the module, plus whatever each attribute read from it routes to.
            Selection::Module if self.index.contains_file(file) => {
                let heads: BTreeSet<&String> =
                    uses.iter().filter_map(|path| path.first()).collect();
                for head in heads {
                    hits.extend(self.resolve(
                        file,
                        Selection::Named(head.clone(), Lookup::Import),
                        &uses_after(uses, head),
                    ));
                }
            }
            // An ignored module forwards every name it binds.
            selection => {
                let names = match (&module.all, selection) {
                    (Some(all), Selection::Star) => all.clone(),
                    _ => self.candidate_names(file, selection == &Selection::Star),
                };
                let lookup = if selection == &Selection::Star && module.all.is_some() {
                    Lookup::Import
                } else {
                    Lookup::Attribute
                };
                for name in names {
                    let after = uses_after(uses, &name);
                    hits.extend(self.resolve(file, Selection::Named(name, lookup), &after));
                }
                if selection == &Selection::Module && module.bindings.is_empty() {
                    hits.insert(ImportDestination::File(file.to_owned()), None);
                }
            }
        }
        self.active.remove(&key);
        // A branch cut by an active ancestor can resolve differently from another caller.
        if self.cycle_cuts == cuts {
            self.cache.insert(key, hits.clone());
        }
        hits
    }

    fn resolve_member(
        &mut self,
        file: &str,
        module: &PythonModule,
        name: &str,
        lookup: Lookup,
        uses: &Uses,
    ) -> Targets {
        for binding in module.bindings.iter().rev() {
            if binding.name == name {
                let hits = match &binding.source {
                    None => {
                        self.names
                            .entry(file.to_owned())
                            .or_default()
                            .insert(name.to_owned());
                        return Targets::from([(ImportDestination::File(file.to_owned()), None)]);
                    }
                    Some((import, Selection::Named(member, Lookup::Import)))
                        if member == name
                            && find_module(self.index, file, import, None).as_deref()
                                == Some(file) =>
                    {
                        let Some(child) = find_module(self.index, file, import, Some(member))
                        else {
                            continue;
                        };
                        self.follow_submodule(&child, uses)
                    }
                    Some((import, selection)) => {
                        self.follow(file, import, selection.clone(), uses, false)
                    }
                };
                return forward(hits, file, binding.line);
            }
            if binding.name == "*"
                && let Some((import, _)) = &binding.source
                && let Some(source) = find_module(self.index, file, import, None)
            {
                let source_module = &self.index.python_modules[&source];
                if !source_module.exports(name) {
                    continue;
                }
                // A wildcard only loads unbound package children named by __all__.
                let lookup = if source_module.all.is_some() {
                    Lookup::Import
                } else {
                    Lookup::Attribute
                };
                let hits = self.resolve(&source, Selection::Named(name.to_owned(), lookup), uses);
                if !hits.is_empty() {
                    return forward(hits, file, binding.line);
                }
            }
        }
        if lookup == Lookup::Import
            && let Some(package) = file.strip_suffix("/__init__.py")
            && let Some(child) = find_in_roots(self.index, name, [package])
        {
            return self.follow_submodule(&child, uses);
        }
        Targets::new()
    }

    fn follow_submodule(&mut self, file: &str, uses: &Uses) -> Targets {
        let mut hits = self.resolve(file, Selection::Module, uses);
        if self.index.contains_file(file) {
            self.read_module(file, &Selection::Module, uses);
            hits.insert(ImportDestination::File(file.to_owned()), None);
        }
        hits
    }

    /// Record what an import reads from the module object or names it binds from `file`.
    fn read_module(&mut self, file: &str, selection: &Selection, uses: &Uses) {
        let heads: BTreeSet<String> = match selection {
            Selection::Named(name, _) => BTreeSet::from([name.clone()]),
            Selection::Module if !uses.is_empty() => {
                uses.iter().filter_map(|path| path.first()).cloned().collect()
            }
            Selection::Module | Selection::Star => {
                self.whole.insert(file.to_owned());
                return;
            }
        };
        self.names.entry(file.to_owned()).or_default().extend(heads);
    }

    fn candidate_names(&self, file: &str, public_only: bool) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        let mut pending = vec![file.to_owned()];
        let mut visited = BTreeSet::new();
        while let Some(file) = pending.pop() {
            if !visited.insert(file.clone()) {
                continue;
            }
            for binding in &self.index.python_modules[&file].bindings {
                if binding.name == "*" {
                    if let Some((import, _)) = &binding.source
                        && let Some(source) = find_module(self.index, &file, import, None)
                    {
                        if let Some(all) = &self.index.python_modules[&source].all {
                            names.extend(
                                all.iter()
                                    .filter(|name| !public_only || !name.starts_with('_'))
                                    .cloned(),
                            );
                        } else {
                            pending.push(source);
                        }
                    }
                } else if !public_only || !binding.name.starts_with('_') {
                    names.insert(binding.name.clone());
                }
            }
        }
        names
    }
}

fn forward(mut hits: Targets, file: &str, line: usize) -> Targets {
    for hop in hits.values_mut() {
        *hop = Some((file.to_owned(), line));
    }
    hits
}

fn find_module(
    index: &SymbolIndex,
    from: &str,
    import: &PythonImport,
    member: Option<&str>,
) -> Option<String> {
    let append = |path: &str| match member {
        Some(name) if path.is_empty() => name.to_owned(),
        Some(name) => format!("{path}/{name}"),
        None => path.to_owned(),
    };
    match import {
        PythonImport::Absolute { path } => find_absolute(index, from, &append(path)),
        PythonImport::Relative { level, module } => {
            let path = resolve_python_relative_path(from, *level, module.as_deref())?;
            find_in_roots(index, &append(&path), [""])
        }
    }
}

/// Find an absolute module path. The importing file's own project comes first, then the
/// repository root. Another project's package is used only when exactly one project provides
/// it: `tests` in a monorepo belongs to the importer's project or to none.
fn find_absolute(index: &SymbolIndex, from: &str, path: &str) -> Option<String> {
    let own = index.python_project_for(from);
    let mut roots = Vec::new();
    if let Some(own) = own.filter(|own| !own.is_empty()) {
        roots.extend([own.to_owned(), format!("{own}/src")]);
    }
    roots.extend([String::new(), "src".to_owned()]);
    if let Some(found) = find_in_roots(index, path, roots.iter().map(String::as_str)) {
        return Some(found);
    }
    let head = path.split('/').next()?;
    let mut providers = index
        .python_providers(head)
        .filter(|(project, _)| Some(*project) != own);
    let (_, root) = providers.next()?;
    if providers.next().is_some() {
        return None;
    }
    find_in_roots(index, path, [root])
}

/// The `(project, root)` pairs, `root` being `project` or `project/src`, that hold a module,
/// package or namespace directory with each top-level name. The repository root is not a project
/// here: `find_absolute` searches it first.
pub(crate) fn project_providers(
    index: &SymbolIndex,
) -> BTreeMap<String, BTreeSet<(String, String)>> {
    let mut providers: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
    for project in index.python_projects().filter(|project| !project.is_empty()) {
        for root in [project.to_owned(), format!("{project}/src")] {
            let prefix = format!("{root}/");
            let files = index
                .python_modules
                .range(prefix.clone()..)
                .map(|(file, _)| file)
                .take_while(|file| file.starts_with(&prefix));
            for file in files {
                let rest = &file[prefix.len()..];
                let head = rest
                    .split_once('/')
                    .map_or_else(|| rest.strip_suffix(".py").unwrap_or(rest), |(dir, _)| dir);
                providers
                    .entry(head.to_owned())
                    .or_default()
                    .insert((project.to_owned(), root.clone()));
            }
        }
    }
    providers
}

fn find_in_roots<'a>(
    index: &SymbolIndex,
    path: &str,
    roots: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    if path.is_empty() {
        return index
            .python_modules
            .contains_key("__init__.py")
            .then(|| "__init__.py".to_owned());
    }
    let mut roots: Vec<String> = roots.into_iter().map(str::to_owned).collect();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        let mut namespaces = Vec::new();
        for root in roots {
            let dir = if root.is_empty() {
                part.to_owned()
            } else {
                format!("{root}/{part}")
            };
            let package = format!("{dir}/__init__.py");
            if index.python_modules.contains_key(&package) {
                if parts.peek().is_none() {
                    return Some(package);
                }
                namespaces = vec![dir];
                break;
            }
            let module = format!("{dir}.py");
            if index.python_modules.contains_key(&module) {
                return parts.peek().is_none().then_some(module);
            }
            namespaces.push(dir);
        }
        roots = namespaces;
    }
    None
}

fn resolve_python_relative_path(
    from_file: &str,
    level: NonZeroUsize,
    module: Option<&str>,
) -> Option<String> {
    let from_dir = dir_of(from_file);
    let mut parts: Vec<&str> = if from_dir == "." {
        Vec::new()
    } else {
        from_dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    // 1 dot = current package; 2 dots = parent package; etc.
    for _ in 1..level.get() {
        parts.pop()?;
    }
    if let Some(rest) = module {
        for seg in rest.split('/') {
            if !seg.is_empty() {
                parts.push(seg);
            }
        }
    }
    Some(parts.join("/"))
}
