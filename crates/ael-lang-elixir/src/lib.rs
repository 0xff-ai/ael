//! Experimental Elixir (`.ex`, `.exs`) language pack with lexical scope resolution and Mix support.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ael_ast::RepoPath;
use ael_ast::core::{self, ImportFlags, LanguageMeta, ModelViews};
use ael_ast::model::{
    DeclKind, ImportRef, ImportResolution, LanguageCapabilities, LanguageMaturity, LineSpan,
    NormalizedSignature, SymbolDetails, SymbolSpan,
};
use ael_ast::paths::{dir_of, has_dir_segment, nearest_ancestor};
use ael_ast::query::{DeclSpec, NodeExt, SpanBuilder, normalize_whitespace, qualify};
use ael_ast::resolve::{ResolutionOutcome, Role};
use smol_str::SmolStr;
use tree_sitter::{Node, Tree};

mod mix;
pub use mix::{MIX_MODEL_ID, MixData, MixManifest, MixModel};

pub const ID: core::LanguageId = core::LanguageId::new("elixir");

pub static META: LanguageMeta = LanguageMeta {
    id: ID,
    exact_filenames: &[],
    collapse_build_variants: false,
    display_name: "Elixir",
    code_fence_tag: "elixir",
    extensions: &["ex", "exs"],
    dir_entry_suffixes: &[],
    accepts_dot_anchor_separator: true,
    accepts_source_roots: false,
    label_comment_forms: &["# @ael-label <tag>"],
    notes: &[
        "Experimental. Add `experimental = [\"lang:elixir\"]` under `[ael]` in `.ael/kcl.mod` to enable Elixir.",
        "Extracts `defmodule`, `defprotocol`, `defimpl`, functions/macros/guards/delegates, `@type`/`@typep`/`@opaque`, and ExUnit `describe`/`test` anchors.",
        "Tracks lexical `alias`, `import`, `require`, `use`, `__MODULE__`, and remote module calls against workspace module providers and `mix.exs` dependencies.",
    ],
    capabilities: LanguageCapabilities {
        symbol_level_imports: false,
        has_transitive_includes: false,
        flat_namespace: false,
        precedent_requires_all_names: false,
        recheck_direct_callers_on_provider_edit: false,
    },
    maturity: LanguageMaturity::Experimental,
};

pub fn register(b: &mut ael_ast::core::RegistryBuilder) {
    b.model(MixModel);
    b.language(ElixirLang);
}

/// Experimental Elixir language adapter for `.ex` and `.exs` files.
#[derive(Debug, Default, Clone, Copy)]
pub struct ElixirLang;

fn is_elixir_test_path(path: &str) -> bool {
    let norm = ael_ast::normalize_repo_path(path);
    let name = norm.rsplit('/').next().unwrap_or(&norm);
    name.ends_with("_test.exs")
        || name == "test_helper.exs"
        || has_dir_segment(&norm, &["test", "tests"])
}

fn canonical(module: &str) -> String {
    module.replace('.', "::")
}

fn normalize_module_raw(raw: &str) -> &str {
    let s = raw.trim();
    s.strip_prefix("Elixir.").unwrap_or(s)
}

fn last_segment(module: &str) -> &str {
    module.rsplit('.').next().unwrap_or(module)
}

fn module_to_dep_name(module: &str) -> String {
    let root = module.split('.').next().unwrap_or(module);
    let mut out = String::with_capacity(root.len() + 4);
    let chars: Vec<char> = root.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_uppercase() {
            let prev_lower = i > 0 && chars[i - 1].is_ascii_lowercase();
            let next_lower = chars.get(i + 1).is_some_and(char::is_ascii_lowercase);
            let prev_upper = i > 0 && chars[i - 1].is_ascii_uppercase();
            if prev_lower || (prev_upper && next_lower) {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

impl core::Language for ElixirLang {
    type FileData = Vec<String>;
    type State = core::ImportProviders<String>;

    fn meta(&self) -> &'static LanguageMeta {
        &META
    }

    fn syntax(&self) -> &'static core::SyntaxRules {
        &core::SyntaxRules {
            comment_kinds: &["comment"],
            label_scope_kinds: &["call"],
            anonymous_scope_kinds: &["anonymous_function"],
            ..core::SyntaxRules::DEFAULT
        }
    }

    fn models(&self) -> &'static [core::ProjectModelId] {
        &[MIX_MODEL_ID]
    }

    fn classify_path(&self, path: &RepoPath, _models: &ModelViews<'_>) -> Role {
        let p = path.as_str();
        let name = p.rsplit('/').next().unwrap_or(p);
        if name == "mix.exs" || has_dir_segment(p, &["config", "examples", "example"]) {
            Role::Irrelevant
        } else if is_elixir_test_path(p) {
            Role::Test
        } else {
            Role::Production
        }
    }

    fn sibling_test_paths(&self, path: &RepoPath) -> Vec<String> {
        let p = path.as_str();
        let (dir, name) = p.rsplit_once('/').map_or(("", p), |(d, n)| (d, n));
        let Some((stem, ext)) = name.rsplit_once('.') else {
            return Vec::new();
        };
        if !matches!(ext, "ex" | "exs") {
            return Vec::new();
        }
        if let Some(rest) = p.strip_prefix("lib/") {
            let test_rel = rest
                .strip_suffix(".ex")
                .or_else(|| rest.strip_suffix(".exs"))
                .unwrap_or(rest);
            return vec![format!("test/{test_rel}_test.exs")];
        }
        if let Some((prefix, rest)) = p.split_once("/lib/") {
            let test_rel = rest
                .strip_suffix(".ex")
                .or_else(|| rest.strip_suffix(".exs"))
                .unwrap_or(rest);
            return vec![format!("{prefix}/test/{test_rel}_test.exs")];
        }
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        vec![format!("{prefix}{stem}_test.exs")]
    }

    fn suggested_ignore(&self, path: &RepoPath, _models: &ModelViews<'_>) -> Option<String> {
        ael_ast::paths::enclosing_dirs(path.as_str())
            .rfind(|dir| {
                matches!(
                    dir.rsplit('/').next(),
                    Some("_build" | "deps" | ".elixir_ls")
                )
            })
            .map(|dir| format!("{}/**", ael_ast::escape_glob_path(dir)))
    }

    fn suggests_ignores(&self) -> bool {
        true
    }

    fn grammar(&self, _: &Path) -> tree_sitter::Language {
        tree_sitter_elixir::LANGUAGE.into()
    }

    fn extract(
        &self,
        file: &RepoPath,
        source: &str,
        tree: &Tree,
    ) -> core::Extracted<Self::FileData> {
        let path = Path::new(file.as_str());
        let is_test_file = is_elixir_test_path(file.as_str());
        let mut extractor = Extractor::new(self.syntax(), path, source, is_test_file);
        extractor.walk(tree.root_node());
        let providers = extractor.providers.into_iter().collect();
        core::Extracted::new(extractor.out.finish(), providers)
    }

    fn resolve(
        &self,
        cx: &core::ResolveCx<'_, Self>,
        span: &SymbolSpan,
        import: &core::ImportRef,
    ) -> ResolutionOutcome {
        let target = import.specifier.as_str();
        let key = canonical(target);
        let files: Vec<String> = cx.state.resolve(&key).to_vec();
        let external_pkg = if files.is_empty() {
            let model = cx.models.get::<MixModel>();
            let dep_prefix = module_to_dep_name(target);
            nearest_ancestor(&model.data.projects, &span.file).and_then(|(_, manifest)| {
                manifest
                    .deps
                    .iter()
                    .find(|dep| {
                        dep_prefix == **dep
                            || dep_prefix
                                .strip_prefix(dep.as_str())
                                .is_some_and(|rest| rest.starts_with('_'))
                    })
                    .cloned()
            })
        } else {
            None
        };
        let external = core::ExternalImport::new(ID, import.specifier.clone(), |ext, name| {
            ext.specifier()
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        })
        .with_resolved_package(external_pkg.map(SmolStr::from));
        let mut resolution = ImportResolution::files_or_external(files, external);
        if !resolution.files.is_empty() {
            let prefix = dir_of(&span.file);
            resolution.files.sort_by_key(|t| {
                (
                    usize::from(dir_of(&t.file) != prefix),
                    t.file.as_str().to_owned(),
                )
            });
        }
        resolution.into()
    }

    fn insert(&self, state: &mut Self::State, file: &RepoPath, _: Role, data: &Self::FileData) {
        state.insert(file, data.clone());
    }

    fn remove(&self, state: &mut Self::State, file: &RepoPath, _: Role, _: &Self::FileData) {
        state.remove(file);
    }
}

#[derive(Clone, Default)]
struct Scope {
    module: String,
    aliases: BTreeMap<String, String>,
    describe: Option<String>,
    in_callable: bool,
}

impl Scope {
    fn resolve_module(&self, raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let absolute = trimmed.starts_with("Elixir.");
        let clean = normalize_module_raw(trimmed);
        if clean == "__MODULE__" {
            return (!self.module.is_empty()).then(|| self.module.clone());
        }
        if let Some(rest) = clean.strip_prefix("__MODULE__.") {
            return (!self.module.is_empty()).then(|| format!("{}.{rest}", self.module));
        }
        if absolute {
            return Some(clean.to_owned());
        }
        let (first, rest) = clean
            .split_once('.')
            .map_or((clean, None), |(f, r)| (f, Some(r)));
        if let Some(target) = self.aliases.get(first) {
            return Some(match rest {
                Some(rest) => format!("{target}.{rest}"),
                None => target.clone(),
            });
        }
        Some(clean.to_owned())
    }

    fn declare_module(&self, raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.starts_with("Elixir.")
            || trimmed == "__MODULE__"
            || trimmed.starts_with("__MODULE__.")
        {
            return self.resolve_module(trimmed);
        }
        let resolved = self.resolve_module(trimmed)?;
        if self.module.is_empty()
            || trimmed
                .split_once('.')
                .is_some_and(|(f, _)| self.aliases.contains_key(f))
        {
            Some(resolved)
        } else {
            Some(format!("{}.{resolved}", self.module))
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct FuncKey {
    module_path: String,
    name: String,
    arity: usize,
    is_public: bool,
}

struct Extractor<'a> {
    source: &'a str,
    role: Role,
    out: SpanBuilder<'a>,
    providers: BTreeSet<String>,
    functions: BTreeMap<FuncKey, usize>,
    seen_imports: BTreeSet<(usize, String)>,
}

enum Task<'t> {
    Enter(Node<'t>),
    Restore(Scope),
}

fn push_rev<'t>(stack: &mut Vec<Task<'t>>, nodes: impl IntoIterator<Item = Node<'t>>) {
    let start = stack.len();
    stack.extend(nodes.into_iter().map(Task::Enter));
    stack[start..].reverse();
}

fn push_scoped<'t>(
    stack: &mut Vec<Task<'t>>,
    prev: Scope,
    nodes: impl IntoIterator<Item = Node<'t>>,
) {
    stack.push(Task::Restore(prev));
    push_rev(stack, nodes);
}

impl<'a> Extractor<'a> {
    fn new(
        syntax: &'static core::SyntaxRules,
        path: &Path,
        source: &'a str,
        is_test: bool,
    ) -> Self {
        Self {
            source,
            role: if is_test {
                Role::Test
            } else {
                Role::Production
            },
            out: SpanBuilder::new(syntax, path, String::new(), source),
            providers: BTreeSet::new(),
            functions: BTreeMap::new(),
            seen_imports: BTreeSet::new(),
        }
    }

    fn walk<'t>(&mut self, root: Node<'t>) {
        let mut scope = Scope::default();
        let mut stack = vec![Task::Enter(root)];
        while let Some(task) = stack.pop() {
            match task {
                Task::Restore(prev) => scope = prev,
                Task::Enter(node) => self.visit(node, &mut scope, &mut stack),
            }
        }
    }

    fn visit<'t>(&mut self, node: Node<'t>, scope: &mut Scope, stack: &mut Vec<Task<'t>>) {
        match node.kind() {
            "unary_operator" => {
                if node.field_str("operator", self.source) == Some("@")
                    && let Some(op) = node.child_by_field_name("operand")
                    && op.kind() == "call"
                {
                    self.visit_attribute(node, op, scope);
                    return;
                }
                push_rev(stack, node.named_child_iter());
            }
            "call" => self.visit_call(node, scope, stack),
            "anonymous_function" => {
                let prev = scope.clone();
                scope.in_callable = true;
                push_scoped(stack, prev, node.named_child_iter());
            }
            "do_block" | "else_block" => {
                push_scoped(stack, scope.clone(), node.named_child_iter());
            }
            _ => push_rev(stack, node.named_child_iter()),
        }
    }

    fn visit_attribute(&mut self, attr_node: Node<'_>, call: Node<'_>, scope: &Scope) {
        let Some(kind_kw) = call.field_str("target", self.source) else {
            return;
        };
        if !matches!(kind_kw, "type" | "typep" | "opaque") || scope.in_callable {
            return;
        }
        let Some(args) = call_args(call) else {
            return;
        };
        let Some(spec) = args.first_named() else {
            return;
        };
        let head = if spec.kind() == "binary_operator"
            && spec.field_str("operator", self.source) == Some("::")
        {
            spec.child_by_field_name("left")
        } else {
            Some(spec)
        };
        let Some(name) = head.and_then(|h| match h.kind() {
            "identifier" => Some(h.text(self.source)),
            "call" => h.field_str("target", self.source),
            _ => None,
        }) else {
            return;
        };
        let mod_path = canonical(&scope.module);
        self.out.push_decl(
            DeclSpec::new(attr_node, DeclKind::TypeAlias, name)
                .module_path(mod_path)
                .public(kind_kw != "typep")
                .role(self.role)
                .signature(Some(normalize_whitespace(attr_node.text(self.source)))),
        );
    }

    fn visit_call<'t>(&mut self, node: Node<'t>, scope: &mut Scope, stack: &mut Vec<Task<'t>>) {
        let Some(target) = node.child_by_field_name("target") else {
            push_rev(stack, node.named_child_iter());
            return;
        };
        if target.kind() == "dot" {
            if let Some(left) = target.child_by_field_name("left")
                && let Some(raw) = module_expr_text(left, self.source)
                && let Some(resolved) = scope.resolve_module(raw)
                && resolved != scope.module
            {
                self.push_import(node, resolved, scope);
            }
            push_args_and_blocks(stack, node);
            return;
        }
        let kw = target.text(self.source);
        match kw {
            "defmodule" => self.visit_defmodule(node, scope, stack, false),
            "defprotocol" => self.visit_defmodule(node, scope, stack, true),
            "defimpl" => self.visit_defimpl(node, scope, stack),
            "alias" => self.visit_alias(node, scope),
            "import" | "require" | "use" => self.visit_directive(node, scope),
            "def" | "defp" | "defmacro" | "defmacrop" | "defguard" | "defguardp"
            | "defdelegate" => self.visit_def(node, kw, scope, stack),
            "describe" if self.role == Role::Test => self.visit_describe(node, scope, stack),
            "test" if self.role == Role::Test => self.visit_test(node, scope, stack),
            _ => push_args_and_blocks(stack, node),
        }
    }

    fn visit_defmodule<'t>(
        &mut self,
        node: Node<'t>,
        scope: &mut Scope,
        stack: &mut Vec<Task<'t>>,
        is_protocol: bool,
    ) {
        let Some(raw) = first_arg(node).and_then(|n| module_expr_text(n, self.source)) else {
            push_args_and_blocks(stack, node);
            return;
        };
        let Some(full_mod) = scope.declare_module(raw) else {
            return;
        };
        let mod_path = canonical(&full_mod);
        let name = last_segment(&full_mod);
        self.providers.insert(mod_path.clone());
        if is_protocol {
            let parent_mod = full_mod
                .rsplit_once('.')
                .map_or(String::new(), |(parent, _)| canonical(parent));
            self.out.push_decl(
                DeclSpec::new(node, DeclKind::Trait, name)
                    .module_path(parent_mod)
                    .qualified(name.to_owned())
                    .public(true)
                    .role(self.role)
                    .signature(header_signature(node, self.source)),
            );
        } else {
            self.out.push_module(
                node,
                mod_path.clone(),
                name,
                mod_path,
                self.role == Role::Production,
                self.role,
            );
        }
        let prev = std::mem::replace(
            scope,
            Scope {
                module: full_mod,
                ..Scope::default()
            },
        );
        push_scoped(stack, prev, block_children(node));
    }

    fn visit_defimpl<'t>(&mut self, node: Node<'t>, scope: &mut Scope, stack: &mut Vec<Task<'t>>) {
        let Some(args) = call_args(node) else {
            return;
        };
        let Some(proto_node) = args.first_named() else {
            return;
        };
        let Some(proto_raw) = module_expr_text(proto_node, self.source) else {
            return;
        };
        let Some(proto) = scope.resolve_module(proto_raw) else {
            return;
        };
        self.push_import(node, proto.clone(), scope);
        let targets = extract_for_targets(args, self.source, scope);
        let targets = if targets.is_empty() && !scope.module.is_empty() {
            vec![scope.module.clone()]
        } else {
            targets
        };
        for target in &targets {
            if target != &scope.module {
                self.push_import(node, target.clone(), scope);
            }
        }
        let primary_mod = if let Some(first) = targets.first() {
            format!("{proto}.{first}")
        } else {
            proto
        };
        let mod_path = canonical(&primary_mod);
        self.providers.insert(mod_path.clone());
        self.out.push_module(
            node,
            mod_path.clone(),
            last_segment(&primary_mod),
            mod_path,
            self.role == Role::Production,
            self.role,
        );
        let prev = std::mem::replace(
            scope,
            Scope {
                module: primary_mod,
                ..Scope::default()
            },
        );
        push_scoped(stack, prev, block_children(node));
    }

    fn visit_alias(&mut self, node: Node<'_>, scope: &mut Scope) {
        let Some(args) = call_args(node) else {
            return;
        };
        let Some(first) = args.first_named() else {
            return;
        };
        let explicit_as = keyword_option(args, "as", self.source)
            .and_then(|v| module_expr_text(v, self.source))
            .map(last_segment);
        for (target, local) in expand_alias_arg(first, self.source, scope, explicit_as) {
            if target != scope.module {
                self.push_import(node, target.clone(), scope);
            }
            scope.aliases.insert(local, target);
        }
    }

    fn visit_directive(&mut self, node: Node<'_>, scope: &Scope) {
        let Some(first) = first_arg(node) else {
            return;
        };
        for (target, _) in expand_alias_arg(first, self.source, scope, None) {
            if target != scope.module {
                self.push_import(node, target, scope);
            }
        }
    }

    fn visit_def<'t>(
        &mut self,
        node: Node<'t>,
        kw: &str,
        scope: &mut Scope,
        stack: &mut Vec<Task<'t>>,
    ) {
        if scope.in_callable {
            return;
        }
        let Some(head_arg) = first_arg(node) else {
            return;
        };
        let Some((name, arity)) = parse_def_head(head_arg, self.source) else {
            push_rev(stack, block_children(node));
            return;
        };
        let is_public = matches!(kw, "def" | "defmacro" | "defguard" | "defdelegate");
        let mod_path = canonical(&scope.module);
        let key = FuncKey {
            module_path: mod_path.clone(),
            name: name.to_owned(),
            arity,
            is_public,
        };
        let clause_span = LineSpan::from_node(node);
        let sig = header_signature(node, self.source);
        self.out.push_decl(
            DeclSpec::new(node, DeclKind::Function, name)
                .module_path(mod_path)
                .public(is_public)
                .role(self.role)
                .signature(sig),
        );
        let new_idx = self.out.spans_mut().len() - 1;
        if let Some(&first_idx) = self.functions.get(&key) {
            let new_span = self.out.spans_mut().pop().unwrap();
            let contiguous = new_idx == first_idx + 1;
            let existing = &mut self.out.spans_mut()[first_idx];
            let prev_span = existing.span;
            if let SymbolDetails::Decl(decl) = &mut existing.details {
                if decl.parts.is_empty() {
                    decl.parts.push(prev_span);
                }
                decl.parts.push(clause_span);
                if let (Some(a), Some(b)) = (
                    decl.body_hash.take(),
                    new_span.as_decl().and_then(|d| d.body_hash.as_deref()),
                ) {
                    let mut hasher = blake3::Hasher::new();
                    hasher.update(a.as_bytes());
                    hasher.update(b.as_bytes());
                    decl.body_hash = Some(hasher.finalize().to_hex().to_string());
                }
            }
            if contiguous {
                existing.span = prev_span.union(clause_span);
            }
        } else {
            self.functions.insert(key, new_idx);
        }
        let prev = scope.clone();
        scope.in_callable = true;
        let tail = call_args(node)
            .into_iter()
            .flat_map(|args| args.named_child_iter().skip(1))
            .chain(block_children(node));
        push_scoped(stack, prev, tail);
    }

    fn visit_describe<'t>(&mut self, node: Node<'t>, scope: &mut Scope, stack: &mut Vec<Task<'t>>) {
        let title = first_arg(node).and_then(|n| static_string(n, self.source));
        let prev = scope.clone();
        if let Some(title) = title {
            scope.describe = Some(title);
        }
        push_scoped(stack, prev, block_children(node));
    }

    fn visit_test<'t>(&mut self, node: Node<'t>, scope: &mut Scope, stack: &mut Vec<Task<'t>>) {
        if let Some(title) = first_arg(node).and_then(|n| static_string(n, self.source)) {
            let qualified = match &scope.describe {
                Some(desc) => qualify(desc, &title),
                None => title.clone(),
            };
            self.out.push_decl(
                DeclSpec::new(node, DeclKind::Function, &title)
                    .module_path(canonical(&scope.module))
                    .qualified(qualified)
                    .test(true)
                    .signature(Some(format!("test \"{title}\""))),
            );
        }
        let prev = scope.clone();
        scope.in_callable = true;
        push_scoped(stack, prev, block_children(node));
    }

    fn push_import(&mut self, node: Node<'_>, target: String, scope: &Scope) {
        let line = node.start_line();
        if !self.seen_imports.insert((line, target.clone())) {
            return;
        }
        let mut import_ref = ImportRef::simple(ID, target.as_str());
        if scope.in_callable {
            import_ref = import_ref.with_flags(ImportFlags::INLINE);
        }
        self.out.push_import_in(
            node,
            canonical(&scope.module),
            target,
            import_ref,
            None,
            self.role,
        );
    }
}

fn block_children<'t>(call: Node<'t>) -> impl Iterator<Item = Node<'t>> {
    call.named_child_iter()
        .filter(|child| matches!(child.kind(), "do_block" | "else_block"))
}

fn push_args_and_blocks<'t>(stack: &mut Vec<Task<'t>>, call: Node<'t>) {
    let nodes = call_args(call)
        .into_iter()
        .flat_map(NodeExt::named_child_iter)
        .chain(block_children(call));
    push_rev(stack, nodes);
}

fn call_args(call: Node<'_>) -> Option<Node<'_>> {
    call.named_child_iter().find(|n| n.kind() == "arguments")
}

fn first_arg(call: Node<'_>) -> Option<Node<'_>> {
    call_args(call)?.first_named()
}

fn keyword_option<'a>(args: Node<'a>, name: &str, source: &str) -> Option<Node<'a>> {
    args.named_child_iter()
        .filter(|n| n.kind() == "keywords")
        .flat_map(NodeExt::named_child_iter)
        .find_map(|pair| {
            let key = pair.child_by_field_name("key")?;
            (key.text(source).trim().trim_end_matches(':') == name)
                .then(|| pair.child_by_field_name("value"))?
        })
}

fn module_expr_text<'a>(node: Node<'a>, source: &'a str) -> Option<&'a str> {
    match node.kind() {
        "alias" => Some(node.text(source)),
        "identifier" if node.text(source) == "__MODULE__" => Some("__MODULE__"),
        "dot" => {
            let left = module_expr_text(node.child_by_field_name("left")?, source)?;
            let right = node.child_by_field_name("right")?;
            if right.kind() == "alias" && left == "__MODULE__" {
                Some(node.text(source))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn expand_alias_arg(
    node: Node<'_>,
    source: &str,
    scope: &Scope,
    explicit_as: Option<&str>,
) -> Vec<(String, String)> {
    if node.kind() == "dot"
        && let (Some(left), Some(right)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        )
        && right.kind() == "tuple"
        && let Some(prefix_raw) = module_expr_text(left, source)
        && let Some(prefix) = scope.resolve_module(prefix_raw)
    {
        return right
            .named_child_iter()
            .filter_map(|elem| {
                let name = module_expr_text(elem, source)?;
                let full = format!("{prefix}.{}", normalize_module_raw(name));
                let local = last_segment(&full).to_owned();
                Some((full, local))
            })
            .collect();
    }
    if let Some(raw) = module_expr_text(node, source)
        && let Some(full) = scope.resolve_module(raw)
    {
        let local = explicit_as
            .map(str::to_owned)
            .unwrap_or_else(|| last_segment(&full).to_owned());
        return vec![(full, local)];
    }
    Vec::new()
}

fn extract_for_targets(args: Node<'_>, source: &str, scope: &Scope) -> Vec<String> {
    let Some(val) = keyword_option(args, "for", source) else {
        return Vec::new();
    };
    let push_one =
        |n: Node<'_>| module_expr_text(n, source).and_then(|raw| scope.resolve_module(raw));
    if val.kind() == "list" {
        val.named_child_iter().filter_map(push_one).collect()
    } else {
        push_one(val).into_iter().collect()
    }
}

fn parse_def_head<'a>(head: Node<'a>, source: &'a str) -> Option<(&'a str, usize)> {
    let unwrapped =
        if head.kind() == "binary_operator" && head.field_str("operator", source) == Some("when") {
            head.child_by_field_name("left")?
        } else {
            head
        };
    match unwrapped.kind() {
        "identifier" => Some((unwrapped.text(source), 0)),
        "call" => {
            let name = unwrapped.field_str("target", source)?;
            let arity = call_args(unwrapped).map_or(0, |args| {
                args.named_child_iter()
                    .filter(|n| n.kind() != "comment")
                    .count()
            });
            Some((name, arity))
        }
        _ => None,
    }
}

fn header_signature(call: Node<'_>, source: &str) -> Option<String> {
    let args = call_args(call)?;
    let first = args.first_named()?;
    let raw = source.get(call.start_byte()..first.end_byte())?;
    Some(NormalizedSignature::new(raw).as_str().to_owned())
}

fn static_string(node: Node<'_>, source: &str) -> Option<String> {
    if node.kind() != "string" {
        return None;
    }
    let mut out = String::new();
    for child in node.named_child_iter() {
        match child.kind() {
            "interpolation" => return None,
            "quoted_content" => out.push_str(child.text(source)),
            _ => {}
        }
    }
    (!out.is_empty()).then_some(out)
}
