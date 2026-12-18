//! Python (`*.py`) Tree-sitter query adapter and module import resolver.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{LazyLock, OnceLock};

use tree_sitter::{Node, Query, QueryCursor, StreamingIterator, Tree};

use ael_ast::core::{
    self, CoreLanguageConventions, ImportFlags, LanguageMeta, ParsedFile, ResolveCx,
};
use ael_ast::model::{
    DeclKind, ExternalImport, ImportDestination, ImportResolution, LanguageCapabilities,
    LanguageMaturity, LineSpan, MappingProvenance, RepoPath, SymbolDetails, SymbolSpan,
};
use ael_ast::paths::dir_of;
use ael_ast::query::{
    DeclSpec, SpanBuilder, compile_query, find_first_descendant_text, node_header_before_trim,
    normalize_whitespace, path_module_parts,
};

use ael_ast::resolve::{ResolutionOutcome, Tier};

mod pyproject;
pub(crate) use pyproject::{PYPROJECT_MODEL_ID, PyProjectModel};

pub const ID: core::LanguageId = core::LanguageId::new("python");

pub static META: LanguageMeta = LanguageMeta {
    conventions: CoreLanguageConventions {
        test_globs: &["**/test_*.py", "**/*_test.py"],
        ..CoreLanguageConventions::EMPTY
    },
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "Python",
    code_fence_tag: "python",
    extensions: &["py"],
    dir_entry_suffixes: &["/__init__.py"],
    accepts_dot_anchor_separator: true,
    accepts_source_roots: true,
    label_comment_forms: &["# @ael-label <tag>"],
    notes: &[
        "Imports follow re-exports through `__init__.py`. `import pkg` reaches only the names the file reads as attributes of `pkg`, unless `pkg` is ignored or a test module, which forwards every name it binds.",
        "An import under `if TYPE_CHECKING:` counts for `arch/forbidden-dep` when it names the repository's own modules, but not when it names an outside package.",
        "Absolute imports search configured `source_roots`, the importer's project, and the repository root in order. A different project can supply a package only if it is the sole provider.",
        "Nested classes qualify through their enclosing classes: `Outer::Inner::method`. `@overload` stubs and their implementation, a property and its setter and deleter, and a name defined in each branch of an `if` or `try` are one symbol.",
        "Functions named `test_*` are test symbols. So are `test_*` methods of a class named `Test*`, `*Test`, `*Tests`, `*TestCase` or `*TestSuite`, of a class derived from a `TestCase`, or of any class in a test file.",
    ],
    capabilities: LanguageCapabilities {
        symbol_level_imports: true,
        has_transitive_includes: false,
        flat_namespace: false,
        precedent_requires_all_names: false,
    },
    maturity: LanguageMaturity::Stable,
};

#[derive(Clone, Default)]
pub struct PythonState {
    python_candidates: OnceLock<BTreeMap<String, Vec<String>>>,
    python_providers: OnceLock<BTreeMap<String, BTreeSet<(String, String)>>>,
}

impl core::Language for PythonLang {
    type FileData = PythonModule;
    type State = PythonState;
    fn meta(&self) -> &'static LanguageMeta {
        &META
    }

    fn models(&self) -> &'static [core::ProjectModelId] {
        &[PYPROJECT_MODEL_ID]
    }

    fn parse(&self, path: &RepoPath, bytes: &[u8]) -> ParsedFile<Self::FileData> {
        core::lower_tree(
            path,
            bytes,
            &META,
            &tree_sitter_python::LANGUAGE.into(),
            self.syntax(),
            Default::default,
            |path, source, tree, _| extract(path, source, tree),
        )
    }

    fn insert(&self, state: &mut Self::State, _: &RepoPath, _: Tier, _: &Self::FileData) {
        self.invalidate_models(state);
    }

    fn remove(&self, state: &mut Self::State, _: &RepoPath, _: Tier, _: &Self::FileData) {
        self.invalidate_models(state);
    }

    fn invalidate_models(&self, state: &mut Self::State) {
        state.python_candidates.take();
        state.python_providers.take();
    }

    fn resolve(&self, cx: &ResolveCx<'_, Self>, span: &SymbolSpan) -> ResolutionOutcome {
        let target = span.import_ref().unwrap().data::<PythonImport>().unwrap();
        resolve(cx, &span.file, target, span).into()
    }

    fn import_names(
        &self,
        cx: &ResolveCx<'_, Self>,
        span: &SymbolSpan,
    ) -> Option<BTreeSet<String>> {
        let module = cx.file_data(&span.file)?;
        module
            .selection(span)
            .names(&module.uses_of(span.start_line(), &span.name))
    }

    fn import_type_only_origin(
        &self,
        cx: &ResolveCx<'_, Self>,
        span: &SymbolSpan,
    ) -> ael_ast::model::TypeOnlyOrigin {
        use ael_ast::model::TypeOnlyOrigin;
        if cx
            .file_data(&span.file)
            .is_some_and(|m| m.type_only.contains(&span.start_line()))
        {
            TypeOnlyOrigin::ProvenTypingGuard
        } else {
            TypeOnlyOrigin::Ordinary
        }
    }

    fn unresolved_source_root_hint(
        &self,
        cx: &ResolveCx<'_, Self>,
        ext: &core::ExternalImport,
    ) -> Option<ael_ast::model::SourceRootHint> {
        use ael_ast::model::SourceRootHint;
        let path = ext.specifier();
        let candidates = cx.candidates();
        let find_hint = |target: &str| {
            let name = target.rsplit('/').next()?;
            let module = format!("/{target}.py");
            let package = format!("/{target}/__init__.py");
            candidates.get(name)?.iter().find_map(|file| {
                let root = file
                    .strip_suffix(&package)
                    .or_else(|| file.strip_suffix(&module))?;
                let root = ael_ast::normalize_source_root(root).ok()?;
                (!cx.roots.contains(&root)).then(|| SourceRootHint {
                    resolver: ID.as_str(),
                    suggested_root: root.to_string(),
                    candidate_file: file.clone(),
                })
            })
        };
        find_hint(path).or_else(|| {
            ext.member()
                .and_then(|sub| find_hint(&format!("{path}/{sub}")))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PythonImport {
    path: String,
    /// Number of leading dots, zero for absolute imports.
    level: usize,
}
impl core::ImportData for PythonImport {
    fn sort_key(&self) -> &str {
        if self.level == 0 {
            "absolute"
        } else {
            "relative"
        }
    }
}

impl PythonImport {
    fn lower(self) -> core::ImportRef {
        let mut flags = ImportFlags::DYNAMIC_NAMES;
        if self.level > 0 {
            flags = flags.union(ImportFlags::RELATIVE);
        }
        let dotted = ".".repeat(self.level) + &self.path.replace('/', ".");
        core::ImportRef::simple(ID, self.path.as_str())
            .with_display_module(dotted)
            .with_flags(flags)
            .with_data(self)
    }
}

pub fn register(b: &mut ael_ast::core::RegistryBuilder) {
    b.model(PyProjectModel);
    b.language(PythonLang);
}

const SYMBOLS_SCM: &str = include_str!("symbols.scm");
static QUERY: LazyLock<Query> =
    LazyLock::new(|| compile_query(&tree_sitter_python::LANGUAGE.into(), SYMBOLS_SCM));

/// Tree-sitter language adapter for Python (`*.py`).
#[derive(Debug, Default, Clone, Copy)]
pub struct PythonLang;

fn extract(path: &Path, source: &str, tree: &Tree) -> (Vec<SymbolSpan>, PythonModule) {
    let mut module = PythonModule::default();
    let mut out = SpanBuilder::new(
        ael_ast::core::Language::syntax(&PythonLang),
        path,
        python_module(path),
        source,
    );

    let path_is_test = META.is_test_path(path);
    let query = &*QUERY;
    let src = source.as_bytes();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, tree.root_node(), src);
    let mut variants = Vec::new();
    let mut guards = BTreeMap::new();

    while let Some(m) = matches.next() {
        // Each pattern captures the item first, then at most one detail.
        let item = m.captures()[0];
        let node = item.node;
        let tag = query.capture_names()[item.index as usize];
        let detail = m.captures().get(1).map(|capture| capture.node);

        match tag {
            "function" | "class" => {
                let Some(name) = detail.and_then(|n| n.utf8_text(src).ok()) else {
                    continue;
                };
                let container = unwrap_decorated(node);
                let Some((scope, branch)) = binding_scope(container) else {
                    continue;
                };
                let sig =
                    node_header_before_trim(node, src, node.child_by_field_name("body"), &[':']);
                let Some((qualified, scope_public)) = scoped_name(scope, name, src) else {
                    continue;
                };
                if matches!(scope, Scope::Module) {
                    module.bind(node, name, None);
                }
                let (kind, test) = match scope {
                    _ if tag == "class" => (class_kind(node, src), false),
                    Scope::Module => (DeclKind::Function, name.starts_with("test_")),
                    Scope::Class(class) => (
                        DeclKind::Method,
                        name.starts_with("test_") && (path_is_test || is_test_class(class, src)),
                    ),
                };
                out.push_decl(
                    DeclSpec::new(node, kind, name)
                        .qualified(qualified.clone())
                        .public(scope_public && !path_is_test && !name.starts_with('_'))
                        .test(test)
                        .signature(sig),
                );
                variants.push(Variant::new(node, container, name, qualified, branch, src));
            }
            "type_alias" | "assignment" if node.parent().is_some_and(|p| p.kind() == "module") => {
                let alias = tag == "type_alias";
                let name = if alias {
                    node.child_by_field_name("left")
                        .and_then(|n| find_first_descendant_text(n, "identifier", src))
                } else {
                    detail.and_then(|n| n.utf8_text(src).ok())
                };
                let Some(name) = name else { continue };
                module.bind(node, name, None);
                if !alias && name == "__all__" {
                    module.all = python_export_list(node, src);
                }
                let kind = if alias {
                    DeclKind::TypeAlias
                } else if is_python_const_name(name) {
                    DeclKind::Const
                } else {
                    DeclKind::Static
                };
                let text = node.utf8_text(src).ok();
                let sig = if alias {
                    text
                } else {
                    text.and_then(|t| t.lines().next())
                };
                out.push_decl(
                    DeclSpec::new(node, kind, name)
                        .public(!name.starts_with('_') && !path_is_test)
                        .signature(sig.map(normalize_whitespace)),
                );
            }
            "import" | "import_from" => {
                if is_type_checking_only(node, src, &mut guards) {
                    module.type_only.insert(node.start_position().row + 1);
                }
                if tag == "import" {
                    module.extract_import(node, &mut out);
                } else {
                    module.extract_from(node, &mut out);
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

/// The name a definition binds in `scope`, qualified through its enclosing classes, and whether
/// every enclosing class is public.
fn scoped_name(scope: Scope<'_>, name: &str, src: &[u8]) -> Option<(String, bool)> {
    match scope {
        Scope::Module => Some((name.to_owned(), true)),
        Scope::Class(class) => {
            let classes = class_path(class, src)?;
            let public = classes.iter().all(|class| !class.starts_with('_'));
            Some((format!("{}::{name}", classes.join("::")), public))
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
    let mut class = class;
    let mut path = Vec::new();
    loop {
        path.push(class.child_by_field_name("name")?.utf8_text(src).ok()?);
        match binding_scope(unwrap_decorated(class))?.0 {
            Scope::Module => break,
            Scope::Class(parent) => class = parent,
        }
    }
    path.reverse();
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
        // `overload`, `typing.overload` and `t.overload` are all the same decorator.
        let named = |suffix: &str| {
            decorators
                .iter()
                .any(|decorator| decorator.rsplit('.').next() == Some(suffix))
        };
        Self {
            qualified,
            start: node.start_position().row + 1,
            overload: named("overload"),
            property: named("property"),
            accessor: decorators.iter().any(|decorator| {
                decorator
                    .strip_prefix(name)
                    .and_then(|rest| rest.strip_prefix('.'))
                    .is_some_and(|accessor| matches!(accessor, "setter" | "getter" | "deleter"))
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
            decl.replace_header(signature_from);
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PythonModule {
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

fn is_type_checking_only(node: Node<'_>, src: &[u8], guards: &mut BTreeMap<usize, bool>) -> bool {
    let mut child = node;
    while let Some(parent) = child.parent() {
        if parent.kind() == "if_statement"
            && parent.child_by_field_name("consequence") == Some(child)
            && let Some(condition) = parent.child_by_field_name("condition")
            && *guards
                .entry(condition.id())
                .or_insert_with(|| proven_guard(condition, src))
        {
            return true;
        }
        child = parent;
    }
    false
}

fn proven_guard(condition: Node<'_>, src: &[u8]) -> bool {
    let text = |node: Node<'_>| node.utf8_text(src).unwrap_or_default();
    let receiver = match condition.kind() {
        "identifier" => condition,
        "attribute"
            if condition.child_by_field_name("attribute").map(text) == Some("TYPE_CHECKING") =>
        {
            let Some(object) = condition
                .child_by_field_name("object")
                .filter(|n| n.kind() == "identifier")
            else {
                return false;
            };
            object
        }
        _ => return false,
    };
    let name = text(receiver);
    let mut nested = false;
    let mut deferred = false;
    for scope in ael_ast::query::ancestors(condition) {
        let function = scope.kind() == "function_definition";
        if scope.kind() == "class_definition" && nested {
            // Class namespaces do not enclose methods or nested classes.
            continue;
        }
        if !matches!(
            scope.kind(),
            "module" | "function_definition" | "class_definition"
        ) {
            continue;
        }
        nested = true;
        if let Some(proven) =
            guard_binding(scope, condition, name, receiver != condition, deferred, src)
        {
            return proven;
        }
        // A closure can observe later rebindings in its enclosing scopes.
        deferred |= function;
    }
    false
}

fn guard_binding(
    scope: Node<'_>,
    condition: Node<'_>,
    name: &str,
    qualified: bool,
    deferred: bool,
    src: &[u8],
) -> Option<bool> {
    let text = |node: Node<'_>| node.utf8_text(src).unwrap_or_default();
    // A later write in any enclosing loop can reach the next evaluation.
    let cutoff = ael_ast::query::ancestors(condition)
        .take_while(|node| *node != scope)
        .filter(|node| matches!(node.kind(), "for_statement" | "while_statement"))
        .map(|node| node.end_byte())
        .last()
        .unwrap_or(condition.start_byte());
    let mut binding = None;
    let mut pending = vec![scope];
    while let Some(node) = pending.pop() {
        let before = node.start_byte() < condition.start_byte();
        // A function-local binding shadows outer names throughout the function.
        if node.start_byte() >= cutoff
            && !deferred
            && (scope.kind() != "function_definition" || binding.is_some())
        {
            continue;
        }
        let field = |key| node.child_by_field_name(key);
        match node.kind() {
            "function_definition" | "class_definition" if node != scope => {
                // Nested locals cannot rebind the enclosing name. Global writes
                // and mutations of the typing module can escape their scope.
                let mut nested = vec![node];
                while let Some(child) = nested.pop() {
                    if (matches!(child.kind(), "global_statement" | "nonlocal_statement")
                        && binds_name(child, name, src))
                        || (matches!(child.kind(), "assignment" | "augmented_assignment")
                            && child.child_by_field_name("left").is_some_and(|n| {
                                n.kind() == "attribute"
                                    && n.child_by_field_name("attribute").map(text)
                                        == Some("TYPE_CHECKING")
                            }))
                    {
                        return Some(false);
                    }
                    nested.extend(child.named_children(&mut child.walk()));
                }
                if field("name").map(text) == Some(name) {
                    binding = Some(false);
                }
                continue;
            }
            "import_statement" | "import_from_statement" => {
                let module = field("module_name").map(text);
                let mut cursor = node.walk();
                for item in node.children_by_field_name("name", &mut cursor) {
                    let source = text(import_name(item));
                    let local = item
                        .child_by_field_name("alias")
                        .map(text)
                        .unwrap_or_else(|| source.split('.').next().unwrap());
                    if local == name {
                        // A conditional import cannot establish a binding after its block.
                        let dominates = node
                            .parent()
                            .is_some_and(|block| block.end_byte() >= condition.end_byte());
                        binding = Some(
                            before
                                && dominates
                                && match module {
                                    Some("typing" | "typing_extensions") => {
                                        !qualified && source == "TYPE_CHECKING"
                                    }
                                    None => {
                                        qualified
                                            && matches!(source, "typing" | "typing_extensions")
                                    }
                                    _ => false,
                                },
                        );
                    }
                }
                if text(node).ends_with('*') {
                    binding = Some(false);
                }
                continue;
            }
            _ => {}
        }
        let target = match node.kind() {
            "assignment" | "augmented_assignment" | "for_statement" => field("left"),
            "named_expression" => field("name"),
            "as_pattern" => field("alias"),
            "type_alias_statement" => field("left"),
            "parameters" | "delete_statement" | "global_statement" | "nonlocal_statement"
            | "case_pattern" => Some(node),
            _ => None,
        };
        if target.is_some_and(|target| binds_name(target, name, src)) {
            binding = Some(false);
        }
        let mut cursor = node.walk();
        let start = pending.len();
        pending.extend(node.named_children(&mut cursor));
        pending[start..].reverse();
    }
    binding
}

fn binds_name(node: Node<'_>, name: &str, src: &[u8]) -> bool {
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        match n.kind() {
            "identifier" if n.utf8_text(src) == Ok(name) => return true,
            "default_parameter" | "typed_default_parameter" => {
                stack.extend(n.child_by_field_name("name"))
            }
            "attribute" => {
                if n.child_by_field_name("attribute")
                    .is_some_and(|a| a.utf8_text(src) == Ok("TYPE_CHECKING"))
                {
                    return true;
                }
            }
            "subscript" | "type" => {}
            _ => stack.extend(n.named_children(&mut n.walk())),
        }
    }
    false
}

/// The name an import binds in the importing file, and the dotted path that the name reaches
/// the imported module through: `import a.b.c` binds `a` and reaches the module as `a.b.c`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LocalName {
    name: String,
    through: Vec<String>,
}

/// Attribute paths read from an imported module object.
type Uses = BTreeSet<Vec<String>>;

/// The first attribute of each path in `uses`: the names read from the module object itself.
fn first_attributes(uses: &Uses) -> BTreeSet<String> {
    uses.iter()
        .filter_map(|path| path.first())
        .cloned()
        .collect()
}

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
    fn selection(&self, span: &SymbolSpan) -> &Selection {
        self.members
            .get(&span.start_line())
            .and_then(|names| names.get(&span.name))
            .unwrap_or(&Selection::Module)
    }

    fn extract_import(&mut self, node: Node<'_>, out: &mut SpanBuilder<'_>) {
        let src = out.source();
        let mut cursor = node.walk();
        for child in node.children_by_field_name("name", &mut cursor) {
            let path = dotted_path(import_name(child), src);
            if path.is_empty() {
                continue;
            }
            let target = PythonImport {
                level: 0,
                path: path.clone(),
            };
            let alias = child
                .child_by_field_name("alias")
                .and_then(|alias| alias.utf8_text(src).ok());
            let mut parts = path.split('/');
            let root = parts.next().unwrap();
            let local = alias.unwrap_or(root);
            let through = if alias.is_some() {
                vec![]
            } else {
                parts.map(str::to_owned).collect()
            };
            let binding = LocalName {
                name: local.to_owned(),
                through,
            };
            self.locals
                .entry(node.start_position().row + 1)
                .or_default()
                .insert(path.clone(), binding);
            if matches!(binding_scope(node), Some((Scope::Module, _))) {
                let bound = if alias.is_some() { path.as_str() } else { root };
                let source = PythonImport {
                    level: 0,
                    path: bound.to_owned(),
                };
                self.bind(child, local, Some((source, Selection::Module)));
            }
            out.push_import(node, path, target.lower());
        }
    }

    fn extract_from(&mut self, node: Node<'_>, out: &mut SpanBuilder<'_>) {
        let src = out.source();
        let Some(source) = node.child_by_field_name("module_name") else {
            return;
        };
        let (level, path) = if source.kind() == "relative_import" {
            let Some(prefix) = source.named_child(0).and_then(|n| n.utf8_text(src).ok()) else {
                return;
            };
            let level = prefix.matches('.').count();
            if level == 0 {
                return;
            }
            (
                level,
                source
                    .named_child(1)
                    .map(|n| dotted_path(n, src))
                    .unwrap_or_default(),
            )
        } else {
            (0, dotted_path(source, src))
        };
        let display = ".".repeat(level) + &path;
        let target = PythonImport { level, path };
        let import = target.clone().lower();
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
            self.members
                .entry(line)
                .or_default()
                .insert(name.clone(), selection.clone());
            let local = child
                .child_by_field_name("alias")
                .and_then(|alias| alias.utf8_text(src).ok())
                .unwrap_or(member);
            if member != "*" {
                self.locals.entry(line).or_default().insert(
                    name.clone(),
                    LocalName {
                        name: local.to_owned(),
                        through: Vec::new(),
                    },
                );
            }
            if matches!(binding_scope(node), Some((Scope::Module, _))) {
                self.bind(child, local, Some((target.clone(), selection)));
            }
            out.push_import(node, name, import.clone());
        }
    }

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
        if names.is_empty() && self.all.is_none() {
            return;
        }
        let mut attributes: BTreeMap<String, Uses> = BTreeMap::new();
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            pending.extend(node.named_children(&mut node.walk()));
            if node.kind() != "identifier" {
                continue;
            }
            let Ok(name) = node.utf8_text(src) else {
                continue;
            };
            if name == "__all__"
                && node.parent().is_some_and(|p| {
                    matches!(
                        p.kind(),
                        "attribute" | "augmented_assignment" | "delete_statement" | "subscript"
                    )
                })
            {
                self.all = None;
            }
            if names.contains(name) {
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
        }
        self.attributes = attributes;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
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
impl Selection {
    fn names(&self, uses: &Uses) -> Option<BTreeSet<String>> {
        match self {
            Self::Named(name, _) => Some(BTreeSet::from([name.clone()])),
            Self::Module if !uses.is_empty() => Some(first_attributes(uses)),
            _ => None,
        }
    }
}

fn resolve(
    index: &ResolveCx<'_, PythonLang>,
    from: &str,
    import: &PythonImport,
    span: &SymbolSpan,
) -> ImportResolution {
    let importer = index.file_data(from);
    let selection = importer.map_or(Selection::Module, |m| m.selection(span).clone());
    let uses = importer
        .map(|module| module.uses_of(span.start_line(), &span.name))
        .unwrap_or_default();
    let mut resolver = PythonResolver {
        index,
        active: BTreeSet::new(),
        cache: BTreeMap::new(),
        cycle_cuts: 0,
        names: BTreeMap::new(),
        whole: BTreeSet::new(),
        mappings: BTreeSet::new(),
    };
    let mut resolution = ImportResolution::default();
    for (destination, hop) in resolver.follow(from, import, selection, &uses, true) {
        if !matches!(&destination, ImportDestination::File(file) if file == from) {
            resolution.add(destination, hop.map(|h| (h.file, h.line)));
        }
    }
    // TYPE_CHECKING suppresses external dependencies only.
    if importer.is_some_and(|m| m.type_only.contains(&span.start_line())) {
        resolution.external.clear();
    }
    resolution.mappings = resolver.mappings;
    for target in &resolution.files {
        if !resolver.whole.contains(&target.file)
            && let Some(names) = resolver.names.remove(&target.file)
        {
            resolution.names.insert(target.file.clone(), names);
        }
    }
    resolution
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct PythonImportRequest {
    file: String,
    selection: Selection,
    uses: Uses,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ReexportHop {
    file: String,
    line: usize,
}

#[derive(Clone, Default)]
struct PythonTargets(BTreeMap<ImportDestination, Option<ReexportHop>>);

impl PythonTargets {
    fn single(dest: ImportDestination, hop: Option<ReexportHop>) -> Self {
        Self(BTreeMap::from([(dest, hop)]))
    }

    fn insert(&mut self, dest: ImportDestination, hop: Option<ReexportHop>) {
        self.0.insert(dest, hop);
    }

    fn extend(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn forward(mut self, file: &str, line: usize) -> Self {
        for hop in self.0.values_mut() {
            *hop = Some(ReexportHop {
                file: file.to_owned(),
                line,
            });
        }
        self
    }
}

impl IntoIterator for PythonTargets {
    type Item = (ImportDestination, Option<ReexportHop>);
    type IntoIter = std::collections::btree_map::IntoIter<ImportDestination, Option<ReexportHop>>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

struct PythonResolver<'a> {
    index: &'a ResolveCx<'a, PythonLang>,
    mappings: BTreeSet<MappingProvenance>,
    active: BTreeSet<PythonImportRequest>,
    cache: BTreeMap<PythonImportRequest, PythonTargets>,
    cycle_cuts: usize,
    /// The names read from each file reached: the definitions found there and the attributes
    /// read from it as a module.
    names: BTreeMap<String, BTreeSet<String>>,
    /// Files reached as a module that is used whole or star-imported, so any name can be read.
    whole: BTreeSet<String>,
}

impl PythonResolver<'_> {
    fn lookup(
        &mut self,
        from: &str,
        import: &PythonImport,
        member: Option<&str>,
    ) -> Option<String> {
        let (file, root) = self.index.find_module(from, import, member)?;
        if let (Some(root), PythonImport { level: 0, path }) = (root, import) {
            self.mappings.insert(MappingProvenance {
                root: root.clone(),
                import: external(path.clone(), member.map(str::to_owned)),
            });
        }
        Some(file)
    }

    /// Resolve `selection` from `import`. `uses` are the attribute paths read from the module
    /// object the request binds, if it binds one.
    fn follow(
        &mut self,
        from: &str,
        import: &PythonImport,
        selection: Selection,
        uses: &Uses,
        direct: bool,
    ) -> PythonTargets {
        if let Some(file) = self.lookup(from, import, None) {
            let retain = (direct || selection == Selection::Module)
                && self.index.files.contains_production(&file);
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
                && let Some(file) = self.lookup(from, import, Some(name))
            {
                return self.follow_submodule(&file, uses);
            }
            let PythonImport { level: 0, path } = import else {
                return PythonTargets::default();
            };
            // A local parent module also shadows a fully qualified external import of its child.
            if path
                .rmatch_indices('/')
                .any(|(i, _)| self.index.find_absolute(from, &path[..i]).is_some())
            {
                return PythonTargets::default();
            }
            let member = match selection {
                Selection::Named(name, Lookup::Import) => Some(name),
                _ => None,
            };
            PythonTargets::single(
                ImportDestination::External(external(path.clone(), member)),
                None,
            )
        }
    }

    fn resolve(&mut self, file: &str, selection: Selection, uses: &Uses) -> PythonTargets {
        let key = PythonImportRequest {
            file: file.to_owned(),
            selection,
            uses: uses.clone(),
        };
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        let cuts = self.cycle_cuts;
        if !self.active.insert(key.clone()) {
            self.cycle_cuts += 1;
            return PythonTargets::default();
        }
        let module = self.index.file_data(file).unwrap();
        let mut hits = PythonTargets::default();
        match &key.selection {
            Selection::Named(name, lookup) => {
                hits = self.resolve_member(file, module, name, *lookup, uses);
            }
            selection => {
                // Production modules are checked at their own imports. Ignored modules forward every binding.
                let (names, lookup) = match (selection, &module.all) {
                    (Selection::Module, _) if self.index.files.contains_production(file) => {
                        (first_attributes(uses), Lookup::Import)
                    }
                    (Selection::Star, Some(all)) => (all.clone(), Lookup::Import),
                    _ => (
                        self.candidate_names(file, selection == &Selection::Star),
                        Lookup::Attribute,
                    ),
                };
                for name in names {
                    let after = uses_after(uses, &name);
                    hits.extend(self.resolve(file, Selection::Named(name, lookup), &after));
                }
                if selection == &Selection::Module
                    && module.bindings.is_empty()
                    && !self.index.files.contains_production(file)
                {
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
    ) -> PythonTargets {
        for binding in module.bindings.iter().rev() {
            if binding.name == name {
                let hits = match &binding.source {
                    None => {
                        self.names
                            .entry(file.to_owned())
                            .or_default()
                            .insert(name.to_owned());
                        return PythonTargets::single(
                            ImportDestination::File(file.to_owned()),
                            None,
                        );
                    }
                    Some((import, Selection::Named(member, Lookup::Import)))
                        if member == name
                            && self
                                .index
                                .find_module(file, import, None)
                                .is_some_and(|(path, _)| path == file) =>
                    {
                        let Some((child, _)) = self.index.find_module(file, import, Some(member))
                        else {
                            continue;
                        };
                        self.follow_submodule(&child, uses)
                    }
                    Some((import, selection)) => {
                        self.follow(file, import, selection.clone(), uses, false)
                    }
                };
                return hits.forward(file, binding.line);
            }
            if binding.name == "*"
                && let Some((import, _)) = &binding.source
                && let Some((source, _)) = self.index.find_module(file, import, None)
            {
                let source_module = self.index.file_data(&source).unwrap();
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
                    return hits.forward(file, binding.line);
                }
            }
        }
        if lookup == Lookup::Import
            && let Some(package) = file.strip_suffix("/__init__.py")
            && let ModuleLookup::Found(child) = self.index.find_in_roots(name, [package])
        {
            return self.follow_submodule(&child, uses);
        }
        PythonTargets::default()
    }

    fn follow_submodule(&mut self, file: &str, uses: &Uses) -> PythonTargets {
        let mut hits = self.resolve(file, Selection::Module, uses);
        if self.index.files.contains_production(file) {
            self.read_module(file, &Selection::Module, uses);
            hits.insert(ImportDestination::File(file.to_owned()), None);
        }
        hits
    }

    /// Record what an import reads from the module object or names it binds from `file`.
    fn read_module(&mut self, file: &str, selection: &Selection, uses: &Uses) {
        if let Some(names) = selection.names(uses) {
            self.names.entry(file.to_owned()).or_default().extend(names);
        } else {
            self.whole.insert(file.to_owned());
        }
    }

    fn candidate_names(&self, file: &str, public_only: bool) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        let mut pending = vec![file.to_owned()];
        let mut visited = BTreeSet::new();
        while let Some(file) = pending.pop() {
            if !visited.insert(file.clone()) {
                continue;
            }
            for binding in &self.index.file_data(&file).unwrap().bindings {
                if binding.name == "*" {
                    if let Some((import, _)) = &binding.source
                        && let Some((source, _)) = self.index.find_module(&file, import, None)
                    {
                        if let Some(all) = &self.index.file_data(&source).unwrap().all {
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

trait PythonCxExt {
    fn find_module(
        &self,
        from: &str,
        import: &PythonImport,
        member: Option<&str>,
    ) -> Option<(String, Option<&RepoPath>)>;
    fn find_absolute(&self, from: &str, path: &str) -> Option<(String, Option<&RepoPath>)>;
    fn candidates(&self) -> &BTreeMap<String, Vec<String>>;
    fn providers(&self) -> &BTreeMap<String, BTreeSet<(String, String)>>;
    fn find_in_roots<'a>(
        &self,
        path: &str,
        roots: impl IntoIterator<Item = &'a str>,
    ) -> ModuleLookup;
}

impl PythonCxExt for ResolveCx<'_, PythonLang> {
    fn find_module(
        &self,
        from: &str,
        import: &PythonImport,
        member: Option<&str>,
    ) -> Option<(String, Option<&RepoPath>)> {
        let append = |path: &str| match member {
            Some(name) if path.is_empty() => name.to_owned(),
            Some(name) => format!("{path}/{name}"),
            None => path.to_owned(),
        };
        if import.level == 0 {
            return self.find_absolute(from, &append(&import.path));
        }
        // Each dot after the first climbs one package.
        let dir = dir_of(from);
        let mut parts: Vec<_> = dir
            .split('/')
            .filter(|p| !p.is_empty() && dir != ".")
            .collect();
        parts.truncate(parts.len().checked_sub(import.level - 1)?);
        parts.extend(import.path.split('/').filter(|p| !p.is_empty()));
        self.find_in_roots(&append(&parts.join("/")), [""])
            .file()
            .map(|file| (file, None))
    }

    /// A different project can supply a missing package only when it is the sole provider.
    fn find_absolute(&self, from: &str, path: &str) -> Option<(String, Option<&RepoPath>)> {
        let projects = &self.models.get::<PyProjectModel>().data.0;
        let own = core::nearest_in_dir(projects, from).map(|(dir, _)| dir);
        let project = own.filter(|dir| !dir.is_empty());
        let src = project.map(|dir| format!("{dir}/src"));
        let defaults = project
            .into_iter()
            .chain(src.as_deref())
            .chain([".", "src"]);
        // Probe each explicit root for the whole request. A default package must not
        // displace an earlier configured namespace. Defaults retain Python's joint search.
        let mut implicit = Vec::new();
        for (dir, configured) in self.search_roots(None, defaults) {
            let dir = if dir == "." { "" } else { dir };
            if let Some(root) = configured {
                match self.find_in_roots(path, [dir]) {
                    ModuleLookup::Found(file) => return Some((file, Some(root))),
                    ModuleLookup::Shadowed => return None,
                    ModuleLookup::Missing => {}
                }
            } else {
                implicit.push(dir);
            }
        }
        match self.find_in_roots(path, implicit) {
            ModuleLookup::Found(file) => return Some((file, None)),
            ModuleLookup::Shadowed => return None,
            ModuleLookup::Missing => {}
        }
        let head = path.split('/').next()?;
        let mut providers = self
            .providers()
            .get(head)
            .into_iter()
            .flatten()
            .filter(|(project, _)| Some(project.as_str()) != own);
        let (_, root) = providers.next()?;
        if providers.next().is_some() {
            return None;
        }
        self.find_in_roots(path, [root.as_str()])
            .file()
            .map(|file| (file, None))
    }

    /// Group by final module name so advisory suffix lookups do not scan every file per import.
    fn candidates(&self) -> &BTreeMap<String, Vec<String>> {
        self.python_candidates.get_or_init(|| {
            let mut candidates = BTreeMap::new();
            for (file, _, _) in self.slot_files() {
                let module = file
                    .strip_suffix("/__init__.py")
                    .or_else(|| file.strip_suffix(".py"))
                    .unwrap_or(file);
                let name = module.rsplit('/').next().unwrap();
                candidates
                    .entry(name.to_owned())
                    .or_insert_with(Vec::new)
                    .push(file.to_owned());
            }
            candidates
        })
    }

    /// The `(project, root)` pairs, `root` being `project` or `project/src`, that hold a module,
    /// package or namespace directory with each top-level name. The repository root is not a project
    /// here: `find_absolute` searches it first.
    fn providers(&self) -> &BTreeMap<String, BTreeSet<(String, String)>> {
        self.python_providers.get_or_init(|| {
            let projects = &self.models.get::<PyProjectModel>().data.0;
            let mut providers = BTreeMap::new();
            for (file, _, _) in self.slot_files() {
                for root in core::enclosing_dirs(file).filter(|dir| !dir.is_empty()) {
                    let rest = &file[root.len() + 1..];
                    let head = rest
                        .split_once('/')
                        .map_or_else(|| rest.strip_suffix(".py").unwrap_or(rest), |(dir, _)| dir);
                    for project in [Some(root), root.strip_suffix("/src")]
                        .into_iter()
                        .flatten()
                        .filter(|p| projects.contains_key(*p))
                    {
                        providers
                            .entry(head.to_owned())
                            .or_insert_with(BTreeSet::new)
                            .insert((project.to_owned(), root.to_owned()));
                    }
                }
            }
            providers
        })
    }

    fn find_in_roots<'a>(
        &self,
        path: &str,
        roots: impl IntoIterator<Item = &'a str>,
    ) -> ModuleLookup {
        use ModuleLookup::{Found, Missing, Shadowed};
        let mut miss = Missing;
        if path.is_empty() {
            return if self.has_slot_file("__init__.py") {
                Found("__init__.py".to_owned())
            } else {
                Missing
            };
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
                if self.has_slot_file(&package) {
                    if parts.peek().is_none() {
                        return Found(package);
                    }
                    miss = Shadowed;
                    namespaces = vec![dir];
                    break;
                }
                let module = format!("{dir}.py");
                if self.has_slot_file(&module) {
                    return if parts.peek().is_none() {
                        Found(module)
                    } else {
                        Shadowed
                    };
                }
                namespaces.push(dir);
            }
            roots = namespaces;
        }
        miss
    }
}

enum ModuleLookup {
    Found(String),
    /// A concrete prefix owns the remainder of the path, even if the child is absent.
    Shadowed,
    Missing,
}

impl ModuleLookup {
    fn file(self) -> Option<String> {
        match self {
            Self::Found(file) => Some(file),
            Self::Shadowed | Self::Missing => None,
        }
    }
}

fn external(path: String, member: Option<String>) -> ExternalImport {
    ael_ast::core::ExternalImport::new(ID, path, |ext, name| {
        let mut parts = ext.specifier().split('/').chain(ext.member());
        name.split(['.', '/']).all(|p| parts.next() == Some(p))
    })
    .with_member(member.map(Into::into))
}
