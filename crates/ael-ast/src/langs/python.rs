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
    LanguageId, PythonImport, ResolvedImportTarget, SymbolSpan,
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
                    let Some(parent) = container.parent() else {
                        continue;
                    };
                    if parent.kind() == "module" {
                        module.bind(node, name, None);
                        let sig = node_header_before_trim(
                            node,
                            src,
                            node.child_by_field_name("body"),
                            &[':'],
                        );
                        out.push_decl(
                            DeclSpec::new(node, DeclKind::Function, name)
                                .public(!name.starts_with('_') && !path_is_test)
                                .test(name.starts_with("test_") || path_is_test)
                                .signature(sig),
                        );
                    } else if let Some((class_name, class_public)) =
                        enclosing_top_level_class(parent, src, path_is_test)
                    {
                        let sig = node_header_before_trim(
                            node,
                            src,
                            node.child_by_field_name("body"),
                            &[':'],
                        );
                        out.push_decl(
                            DeclSpec::new(node, DeclKind::Method, name)
                                .qualified(format!("{class_name}::{name}"))
                                .public(class_public && !name.starts_with('_'))
                                .test(name.starts_with("test_"))
                                .signature(sig),
                        );
                    }
                }
                "class" => {
                    let container = unwrap_decorated(node);
                    if !container.parent().is_some_and(|p| p.kind() == "module") {
                        continue;
                    }
                    if let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) {
                        module.bind(node, name, None);
                        let sig = node_header_before_trim(
                            node,
                            src,
                            node.child_by_field_name("body"),
                            &[':'],
                        );
                        out.push_decl(
                            DeclSpec::new(node, DeclKind::Class, name)
                                .public(!name.starts_with('_') && !path_is_test)
                                .signature(sig),
                        );
                    }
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
                "import" => extract_python_import(node, &mut out, &mut module),
                "import_from" => extract_python_from(node, &mut out, &mut module),
                _ => {}
            }
        }

        module.bindings.sort_by_key(|binding| binding.position);
        (out.finish(), module)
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
        resolve_request(ctx, module, Selection::Module).files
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

fn enclosing_top_level_class<'a>(
    block: Node<'_>,
    src: &'a [u8],
    path_is_test: bool,
) -> Option<(&'a str, bool)> {
    if block.kind() != "block" {
        return None;
    }
    let class_node = block.parent().filter(|p| p.kind() == "class_definition")?;
    let class_container = unwrap_decorated(class_node);
    if !class_container
        .parent()
        .is_some_and(|p| p.kind() == "module")
    {
        return None;
    }
    let class_name = class_node
        .child_by_field_name("name")
        .and_then(|n| n.utf8_text(src).ok())?;
    let class_public = !class_name.starts_with('_') && !path_is_test;
    Some((class_name, class_public))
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
}

#[derive(Debug, Clone)]
struct PythonBinding {
    name: String,
    position: usize,
    line: usize,
    source: Option<(PythonImport, Selection)>,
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
        if node
            .parent()
            .is_some_and(|parent| parent.kind() == "module")
        {
            let alias = child
                .child_by_field_name("alias")
                .and_then(|alias| alias.utf8_text(src).ok());
            let root = path.split('/').next().unwrap();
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
        module
            .members
            .entry(node.start_position().row + 1)
            .or_default()
            .insert(name.clone(), selection.clone());
        if node
            .parent()
            .is_some_and(|parent| parent.kind() == "module")
        {
            let local = child
                .child_by_field_name("alias")
                .and_then(|alias| alias.utf8_text(src).ok())
                .unwrap_or(member);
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

pub(crate) fn resolve_span(
    ctx: &ImportResolveCtx<'_>,
    import: &PythonImport,
    span: &SymbolSpan,
) -> ImportResolution {
    let selection = ctx
        .index
        .python_modules
        .get(ctx.from_file)
        .and_then(|module| module.members.get(&span.start_line()))
        .and_then(|members| members.get(&span.name))
        .cloned()
        .unwrap_or(Selection::Module);
    resolve_request(ctx, import, selection)
}

fn resolve_request(
    ctx: &ImportResolveCtx<'_>,
    import: &PythonImport,
    selection: Selection,
) -> ImportResolution {
    let mut resolver = PythonResolver {
        index: ctx.index,
        active: BTreeSet::new(),
        cache: BTreeMap::new(),
        cycle_cuts: 0,
    };
    let mut resolution = ImportResolution::default();
    for (destination, hop) in resolver.follow(ctx.from_file, import, selection, true) {
        if !matches!(&destination, ImportDestination::File(file) if file == ctx.from_file) {
            resolution.add(destination, hop);
        }
    }
    resolution
}

type Targets = BTreeMap<ImportDestination, Option<(String, usize)>>;
type Request = (String, Selection);

struct PythonResolver<'a> {
    index: &'a SymbolIndex,
    active: BTreeSet<Request>,
    cache: BTreeMap<Request, Targets>,
    cycle_cuts: usize,
}

impl PythonResolver<'_> {
    fn follow(
        &mut self,
        from: &str,
        import: &PythonImport,
        selection: Selection,
        direct: bool,
    ) -> Targets {
        if let Some(file) = find_module(self.index, from, import, None) {
            let retain =
                (direct || selection == Selection::Module) && self.index.contains_file(&file);
            let mut hits = self.resolve(&file, selection);
            if retain {
                hits.insert(ImportDestination::File(file), None);
            }
            hits
        } else {
            if let Selection::Named(name, Lookup::Import) = &selection
                && let Some(file) = find_module(self.index, from, import, Some(name))
            {
                return self.follow_submodule(&file);
            }
            let PythonImport::Absolute { path } = import else {
                return Targets::new();
            };
            // A local parent module also shadows a fully qualified external import of its child.
            if path.rsplit_once('/').is_some_and(|(parent, _)| {
                let mut ancestors = std::iter::once(parent)
                    .chain(parent.rmatch_indices('/').map(|(end, _)| &parent[..end]));
                ancestors.any(|path| find_in_roots(self.index, path, ["", "src"]).is_some())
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

    fn resolve(&mut self, file: &str, selection: Selection) -> Targets {
        let key = (file.to_owned(), selection);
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
                hits = self.resolve_member(file, module, name, *lookup);
            }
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
                    hits.extend(self.resolve(file, Selection::Named(name, lookup)));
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
    ) -> Targets {
        for binding in module.bindings.iter().rev() {
            if binding.name == name {
                let hits = match &binding.source {
                    None => {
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
                        self.follow_submodule(&child)
                    }
                    Some((import, selection)) => {
                        self.follow(file, import, selection.clone(), false)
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
                let hits = self.resolve(&source, Selection::Named(name.to_owned(), lookup));
                if !hits.is_empty() {
                    return forward(hits, file, binding.line);
                }
            }
        }
        if lookup == Lookup::Import
            && let Some(package) = file.strip_suffix("/__init__.py")
            && let Some(child) = find_in_roots(self.index, name, [package])
        {
            return self.follow_submodule(&child);
        }
        Targets::new()
    }

    fn follow_submodule(&mut self, file: &str) -> Targets {
        let mut hits = self.resolve(file, Selection::Module);
        if self.index.contains_file(file) {
            hits.insert(ImportDestination::File(file.to_owned()), None);
        }
        hits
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
        PythonImport::Absolute { path } => find_in_roots(index, &append(path), ["", "src"]),
        PythonImport::Relative { level, module } => {
            let path = resolve_python_relative_path(from, *level, module.as_deref())?;
            find_in_roots(index, &append(&path), [""])
        }
    }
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
