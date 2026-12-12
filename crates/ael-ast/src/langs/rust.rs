//! Rust (`*.rs`) Tree-sitter query adapter and import resolver.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;

use tree_sitter::{Language, Node, Query, QueryCursor, StreamingIterator, Tree};

use crate::index::{ImportResolveCtx, RustTargetScope, SymbolIndex};
use crate::langs::LanguageSpec;
use crate::model::{
    DeclKind, ImportBinding, ImportRef, LanguageId, ResolvedImportTarget, SymbolSpan,
};
use crate::query::{
    DeclSpec, SpanBuilder, brace_or_semi_signature, compile_query, has_child_text,
    normalize_whitespace, path_module_parts,
};

const MAX_REEXPORT_HOPS: usize = 12;

const SYMBOLS_SCM: &str = include_str!("../../queries/rust/symbols.scm");
static QUERY: OnceLock<Query> = OnceLock::new();

/// Tree-sitter language adapter for Rust (`*.rs`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RustLang;

impl RustLang {
    fn query(&self) -> &'static Query {
        QUERY.get_or_init(|| compile_query(&tree_sitter_rust::LANGUAGE.into(), SYMBOLS_SCM))
    }
}

impl LanguageSpec for RustLang {
    fn language_id(&self) -> LanguageId {
        LanguageId::Rust
    }

    fn ts_language(&self, _path: &Path) -> Language {
        tree_sitter_rust::LANGUAGE.into()
    }

    fn comment_node_kinds(&self) -> &'static [&'static str] {
        &["line_comment", "block_comment"]
    }

    fn extract_symbols_from_tree(&self, path: &Path, source: &str, tree: &Tree) -> Vec<SymbolSpan> {
        let base_module = rust_module(path);
        let mut out = SpanBuilder::new(path, base_module.clone(), source);

        let query = self.query();
        let src = source.as_bytes();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(query, tree.root_node(), src);

        while let Some(m) = matches.next() {
            let mut item_node: Option<(&str, Node<'_>)> = None;
            let mut name_node: Option<Node<'_>> = None;
            let mut import_arg: Option<Node<'_>> = None;

            for cap in m.captures() {
                let cap_name = query.capture_names()[cap.index as usize];
                match cap_name {
                    "name" => name_node = Some(cap.node),
                    "import_arg" => import_arg = Some(cap.node),
                    other => item_node = Some((other, cap.node)),
                }
            }

            let Some((tag, node)) = item_node else {
                continue;
            };
            let Some((module_path, enclosing_type, in_cfg_test)) =
                rust_context(node, src, &base_module)
            else {
                continue;
            };

            if tag == "import" {
                if !in_cfg_test && let Some(arg) = import_arg {
                    let is_reexport =
                        has_child_text(node, src, "visibility_modifier", |t| t.starts_with("pub"));
                    let mut imports = Vec::new();
                    rust_imports_detailed(arg, src, "", &mut imports);
                    for imp in imports {
                        out.push_import_in(
                            imp.node,
                            module_path.clone(),
                            imp.raw_path.clone(),
                            ImportRef::RustPath(imp.raw_path),
                            Some(ImportBinding {
                                local_name: imp.local_name,
                                is_reexport,
                            }),
                        );
                    }
                }
                continue;
            }

            let Some(name) = name_node.and_then(|n| n.utf8_text(src).ok()) else {
                continue;
            };

            if tag == "module" {
                let nested = format!("{module_path}::{name}");
                let is_public = !in_cfg_test
                    && has_child_text(node, src, "visibility_modifier", |t| t == "pub");
                out.push_module(node, nested.clone(), name, nested, is_public);
                continue;
            }

            let (kind, qualified, signature) = match tag {
                "struct" => (
                    DeclKind::Struct,
                    name.to_string(),
                    rust_signature(node, src),
                ),
                "enum" => (DeclKind::Enum, name.to_string(), rust_signature(node, src)),
                "trait" => (DeclKind::Trait, name.to_string(), rust_signature(node, src)),
                "type_alias" => (
                    DeclKind::TypeAlias,
                    qualify_in_type(enclosing_type.as_deref(), name),
                    rust_signature(node, src),
                ),
                "const" => (
                    DeclKind::Const,
                    qualify_in_type(enclosing_type.as_deref(), name),
                    rust_signature(node, src),
                ),
                "static" => (
                    DeclKind::Static,
                    name.to_string(),
                    rust_signature(node, src),
                ),
                "function" | "function_sig" => {
                    let (kind, qualified) = enclosing_type.as_deref().map_or_else(
                        || (DeclKind::Function, name.to_string()),
                        |ty| (DeclKind::Method, format!("{ty}::{name}")),
                    );
                    (kind, qualified, rust_signature(node, src))
                }
                _ => continue,
            };

            let is_test = kind == DeclKind::Function
                && node.kind() == "function_item"
                && has_test_attribute(node, src);

            out.push_decl(
                DeclSpec::new(node, kind, name)
                    .qualified(qualified)
                    .module_path(module_path)
                    .public(
                        !in_cfg_test
                            && has_child_text(node, src, "visibility_modifier", |t| t == "pub"),
                    )
                    .test(is_test)
                    .signature(signature),
            );
        }

        let mut seen_inline: BTreeSet<(String, String, usize)> = BTreeSet::new();
        collect_rust_inline_and_body_imports(
            tree.root_node(),
            src,
            &base_module,
            false,
            &mut seen_inline,
            &mut out,
        );

        out.finish()
    }

    fn resolve_import(&self, ctx: &ImportResolveCtx<'_>, import: &ImportRef) -> Vec<String> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for target in self.resolve_import_detailed(ctx, import) {
            if seen.insert(target.file.clone()) {
                out.push(target.file);
            }
        }
        out
    }

    fn resolve_import_detailed(
        &self,
        ctx: &ImportResolveCtx<'_>,
        import: &ImportRef,
    ) -> Vec<ResolvedImportTarget> {
        let ImportRef::RustPath(raw) = import else {
            return Vec::new();
        };
        resolve_rust_import_detailed(ctx, raw)
    }
}

enum RustTargetMatch {
    External(Vec<String>),
    SelfOnly,
    None,
}

fn resolve_rust_import_detailed(
    ctx: &ImportResolveCtx<'_>,
    raw: &str,
) -> Vec<ResolvedImportTarget> {
    let caller_scope = ctx.index.rust_effective_target_scope(ctx.from_file);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let is_trailing_glob = trimmed.ends_with("::*");
    let base_raw = trimmed.strip_suffix("::*").unwrap_or(trimmed);

    let mut initial_paths = Vec::new();
    let mut binding_visited = BTreeSet::new();
    resolve_raw_start(
        ctx.index,
        base_raw,
        ctx.module_path,
        caller_scope,
        0,
        &mut binding_visited,
        &mut initial_paths,
    );

    let mut results: BTreeSet<ResolvedImportTarget> = BTreeSet::new();
    let mut visited = BTreeSet::new();
    for (canonical, crate_root, cross_crate) in initial_paths {
        resolve_canonical_with_reexports(
            ctx,
            &canonical,
            &crate_root,
            if cross_crate {
                RustTargetScope::Lib
            } else {
                caller_scope
            },
            cross_crate,
            is_trailing_glob,
            0,
            &mut visited,
            None,
            &[],
            &mut results,
        );
    }

    // Deduplicate targets by file, preferring entries that explain a re-export hop.
    let mut by_file: std::collections::BTreeMap<String, Option<(String, usize)>> =
        std::collections::BTreeMap::new();
    for target in results {
        by_file
            .entry(target.file)
            .and_modify(|existing| {
                if existing.is_none() && target.via_reexport.is_some() {
                    *existing = target.via_reexport.clone();
                }
            })
            .or_insert(target.via_reexport);
    }
    by_file
        .into_iter()
        .map(|(file, via_reexport)| ResolvedImportTarget { file, via_reexport })
        .collect()
}

/// Resolve an initial raw Rust path (possibly prefixed with `::`, `crate::`, `self::`, `super::`,
/// a local binding alias, a child submodule, or a workspace crate ident) into canonical
/// `(canonical_path, crate_root, is_cross_crate)` targets.
fn resolve_raw_start(
    index: &SymbolIndex,
    raw: &str,
    source_module: &str,
    caller_scope: RustTargetScope,
    depth: usize,
    visited: &mut BTreeSet<(String, String)>,
    out: &mut Vec<(String, String, bool)>,
) {
    if depth > MAX_REEXPORT_HOPS || raw.is_empty() {
        return;
    }
    if !visited.insert((source_module.to_string(), raw.to_string())) {
        return;
    }

    // Leading `::` in Rust 2021 starts in the extern crate prelude — never captured by local `mod`.
    if let Some(extern_path) = raw.strip_prefix("::") {
        let (first, rest) = extern_path.split_once("::").unwrap_or((extern_path, ""));
        if let Some(roots) = index.rust_crate_roots_for(first) {
            for root in roots {
                let canonical = if rest.is_empty() {
                    root.clone()
                } else {
                    format!("{root}::{rest}")
                };
                out.push((canonical, root.clone(), true));
            }
        }
        return;
    }

    let (first, rest) = raw.split_once("::").unwrap_or((raw, ""));
    let crate_root = rust_crate_root(source_module);
    if matches!(first, "crate" | "self" | "super") {
        if let Some(canonical) = resolve_rust_path(raw, source_module) {
            out.push((canonical, crate_root.to_string(), false));
        }
        return;
    }

    let logical_mod = logical_rust_module(source_module, crate_root);
    let logical_key = logical_mod.as_ref();

    // 1. Bare relative child module or local symbol inside `source_module` (e.g. `pub use
    //    batch::WriteBatch;` in `src/lib.rs` or `use writer::PersistMode;` in `src/journal/mod.rs`).
    if has_local_child_or_symbol(index, logical_key, first, crate_root, caller_scope, false) {
        out.push((
            format!("{logical_key}::{raw}"),
            crate_root.to_string(),
            false,
        ));
        return;
    }

    // 2. Local binding in `source_module` (including private `use crate::backend as b;` referenced
    //    by a sibling `pub use b::Secret;`).
    if let Some(entries) = index.rust_bindings_for(logical_key, first) {
        let mut matched = false;
        for entry in entries {
            if !target_scope_allows(caller_scope, entry.target_scope, crate_root, index, false) {
                continue;
            }
            let entry_base = entry
                .raw_target
                .strip_suffix("::*")
                .unwrap_or(&entry.raw_target);
            if (entry_base == raw || entry_base == first) && entry.source_module == source_module {
                continue;
            }
            matched = true;
            let rewritten = if rest.is_empty() {
                entry_base.to_string()
            } else {
                format!("{entry_base}::{rest}")
            };
            resolve_raw_start(
                index,
                &rewritten,
                &entry.source_module,
                entry.target_scope,
                depth + 1,
                visited,
                out,
            );
        }
        if matched {
            return;
        }
    }

    // 3. Cross-crate workspace member lookup (e.g. `ael_model::Graph`).
    if let Some(roots) = index.rust_crate_roots_for(first) {
        for root in roots {
            let canonical = if rest.is_empty() {
                root.clone()
            } else {
                format!("{root}::{rest}")
            };
            out.push((canonical, root.clone(), true));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_canonical_with_reexports(
    ctx: &ImportResolveCtx<'_>,
    canonical: &str,
    crate_root: &str,
    scope: RustTargetScope,
    cross_crate: bool,
    is_trailing_glob: bool,
    depth: usize,
    visited: &mut BTreeSet<(String, RustTargetScope, bool)>,
    first_hop: Option<(String, usize)>,
    barrels: &[String],
    out: &mut BTreeSet<ResolvedImportTarget>,
) {
    if depth > MAX_REEXPORT_HOPS {
        return;
    }
    if !visited.insert((canonical.to_string(), scope, cross_crate)) {
        return;
    }

    // Strip any virtual `::lib` / `::main` segment right after `crate_root` when scanning prefixes.
    let norm_canonical = logical_rust_module(canonical, crate_root);
    let tail_str = norm_canonical
        .as_ref()
        .strip_prefix(crate_root)
        .and_then(|s| s.strip_prefix("::"))
        .unwrap_or("");
    let tail_segs: Vec<&str> = if tail_str.is_empty() {
        Vec::new()
    } else {
        tail_str.split("::").collect()
    };

    // Walk left-to-right across prefixes `(prefix, seg)` to rewrite any `pub use` re-exports
    // before falling back to module/symbol resolution.
    let mut prefix = crate_root.to_string();
    for (idx, &seg) in tail_segs.iter().enumerate() {
        let rest_segs = &tail_segs[idx + 1..];

        // Precedence: a concrete local child module or declaration takes precedence over globs and
        // avoids hijacking a locally defined name.
        let has_local =
            has_local_child_or_symbol(ctx.index, &prefix, seg, crate_root, scope, cross_crate);

        if !has_local {
            // 1. Explicit named re-export `(prefix, seg)` (union over `#[cfg]` alternatives).
            if let Some(entries) = ctx.index.rust_bindings_for(&prefix, seg) {
                let matching: Vec<_> = entries
                    .iter()
                    .filter(|e| {
                        e.is_reexport
                            && target_scope_allows(
                                scope,
                                e.target_scope,
                                crate_root,
                                ctx.index,
                                cross_crate,
                            )
                    })
                    .collect();
                if !matching.is_empty() {
                    for entry in matching {
                        let next_hop = first_hop
                            .clone()
                            .or_else(|| Some((entry.from_file.clone(), entry.line)));
                        let mut next_barrels = barrels.to_vec();
                        if (prefix != crate_root || cross_crate)
                            && entry.from_file != ctx.from_file
                            && ctx.index.contains_file(&entry.from_file)
                            && !next_barrels.contains(&entry.from_file)
                        {
                            next_barrels.push(entry.from_file.clone());
                        }
                        let entry_base = entry
                            .raw_target
                            .strip_suffix("::*")
                            .unwrap_or(&entry.raw_target);
                        let mut resolved_targets = Vec::new();
                        let mut b_vis = BTreeSet::new();
                        resolve_raw_start(
                            ctx.index,
                            entry_base,
                            &entry.source_module,
                            entry.target_scope,
                            0,
                            &mut b_vis,
                            &mut resolved_targets,
                        );
                        if resolved_targets.is_empty() {
                            // External crate rewrite (e.g. `pub use lsm_tree::Slice;`):
                            // same-crate importers end empty; cross-crate importers still depend
                            // on the target workspace crate's `lib.rs`.
                            if cross_crate {
                                emit_cross_crate_lib_fallback(ctx, crate_root, &None, out);
                            }
                            continue;
                        }
                        for (base_canon, next_crate_root, next_cross) in resolved_targets {
                            // Do not jump across a third Cargo crate boundary through an allowed
                            // facade crate's `pub use other_crate::Item;` re-export; a caller
                            // importing `facade::Item` depends on `facade`, not `other_crate`.
                            if cross_crate && next_crate_root != crate_root {
                                emit_cross_crate_lib_fallback(ctx, crate_root, &None, out);
                                continue;
                            }
                            let rewritten = if rest_segs.is_empty() {
                                base_canon
                            } else {
                                format!("{base_canon}::{}", rest_segs.join("::"))
                            };
                            let next_scope = if next_cross {
                                RustTargetScope::Lib
                            } else if next_crate_root == crate_root {
                                scope
                            } else {
                                entry.target_scope
                            };
                            resolve_canonical_with_reexports(
                                ctx,
                                &rewritten,
                                &next_crate_root,
                                next_scope,
                                cross_crate || next_cross,
                                is_trailing_glob,
                                depth + 1,
                                visited,
                                next_hop.clone(),
                                &next_barrels,
                                out,
                            );
                        }
                    }
                    return;
                }
            }

            // 2. Glob re-exports `pub use target::*;` in `prefix`.
            if let Some(globs) = ctx.index.rust_globs_for(&prefix) {
                let matching_globs: Vec<_> = globs
                    .iter()
                    .filter(|e| {
                        e.is_reexport
                            && target_scope_allows(
                                scope,
                                e.target_scope,
                                crate_root,
                                ctx.index,
                                cross_crate,
                            )
                    })
                    .collect();
                let mut resolved_any_glob = false;
                for entry in matching_globs {
                    let entry_base = entry
                        .raw_target
                        .strip_suffix("::*")
                        .unwrap_or(&entry.raw_target);
                    let mut glob_bases = Vec::new();
                    let mut b_vis = BTreeSet::new();
                    resolve_raw_start(
                        ctx.index,
                        entry_base,
                        &entry.source_module,
                        entry.target_scope,
                        0,
                        &mut b_vis,
                        &mut glob_bases,
                    );
                    for (glob_base, next_crate_root, next_cross) in glob_bases {
                        if cross_crate && next_crate_root != crate_root {
                            emit_cross_crate_lib_fallback(ctx, crate_root, &None, out);
                            resolved_any_glob = true;
                            continue;
                        }
                        let next_scope = if next_cross {
                            RustTargetScope::Lib
                        } else {
                            entry.target_scope
                        };
                        if !module_exports_or_declares(
                            ctx.index,
                            &glob_base,
                            seg,
                            &next_crate_root,
                            next_scope,
                            cross_crate || next_cross,
                            0,
                            &mut BTreeSet::new(),
                        ) {
                            continue;
                        }
                        resolved_any_glob = true;
                        let next_hop = first_hop
                            .clone()
                            .or_else(|| Some((entry.from_file.clone(), entry.line)));
                        let mut next_barrels = barrels.to_vec();
                        if (prefix != crate_root || cross_crate)
                            && entry.from_file != ctx.from_file
                            && ctx.index.contains_file(&entry.from_file)
                            && !next_barrels.contains(&entry.from_file)
                        {
                            next_barrels.push(entry.from_file.clone());
                        }
                        let rewritten = if rest_segs.is_empty() {
                            format!("{glob_base}::{seg}")
                        } else {
                            format!("{glob_base}::{seg}::{}", rest_segs.join("::"))
                        };
                        resolve_canonical_with_reexports(
                            ctx,
                            &rewritten,
                            &next_crate_root,
                            next_scope,
                            cross_crate || next_cross,
                            is_trailing_glob,
                            depth + 1,
                            visited,
                            next_hop,
                            &next_barrels,
                            out,
                        );
                    }
                }
                if resolved_any_glob {
                    return;
                }
            }
        }

        prefix.push_str("::");
        prefix.push_str(seg);
    }

    // Consumer wildcard (`use crate::facade::*;`): follow only re-exported names actually
    // referenced as unqualified identifiers in the importing file AND not shadowed by a local
    // declaration or explicit `use` binding in the importing module.
    if is_trailing_glob && let Some(used_idents) = ctx.index.rust_file_idents(ctx.from_file) {
        let caller_crate_root = rust_crate_root(ctx.module_path);
        let caller_logical_mod = logical_rust_module(ctx.module_path, caller_crate_root);
        let caller_scope = ctx.index.rust_effective_target_scope(ctx.from_file);
        let mut candidate_names = BTreeSet::new();
        collect_exported_names_in_module(
            ctx.index,
            norm_canonical.as_ref(),
            crate_root,
            scope,
            cross_crate,
            0,
            &mut BTreeSet::new(),
            &mut candidate_names,
        );
        for name in candidate_names {
            if !used_idents.contains(&name) {
                continue;
            }
            let shadowed_by_local = has_local_child_or_symbol(
                ctx.index,
                caller_logical_mod.as_ref(),
                &name,
                caller_crate_root,
                caller_scope,
                false,
            );
            let shadowed_by_binding = ctx
                .index
                .rust_bindings_for(caller_logical_mod.as_ref(), &name)
                .is_some_and(|es| {
                    es.iter().any(|e| {
                        target_scope_allows(
                            caller_scope,
                            e.target_scope,
                            caller_crate_root,
                            ctx.index,
                            false,
                        )
                    })
                });
            if shadowed_by_local || shadowed_by_binding {
                continue;
            }
            let expanded = format!("{norm_canonical}::{name}");
            resolve_canonical_with_reexports(
                ctx,
                &expanded,
                crate_root,
                scope,
                cross_crate,
                false,
                depth + 1,
                visited,
                first_hop.clone(),
                barrels,
                out,
            );
        }
    }

    // No further re-export rewrite matched: resolve directly to defining module or symbol file.
    let final_match =
        resolve_final_rust_target(ctx, norm_canonical.as_ref(), crate_root, scope, cross_crate);
    match final_match {
        RustTargetMatch::External(files) => {
            for file in files {
                out.insert(ResolvedImportTarget {
                    file,
                    via_reexport: first_hop.clone(),
                });
            }
            for barrel in barrels {
                if barrel != ctx.from_file {
                    out.insert(ResolvedImportTarget {
                        file: barrel.clone(),
                        via_reexport: None,
                    });
                }
            }
        }
        RustTargetMatch::SelfOnly => {}
        RustTargetMatch::None => {
            if cross_crate {
                emit_cross_crate_lib_fallback(ctx, crate_root, &first_hop, out);
            } else if is_trailing_glob && norm_canonical.as_ref() != crate_root {
                // Bare `use crate::sub::*;` where `sub` itself is an ignored barrel: keep barrels.
                for barrel in barrels {
                    if barrel != ctx.from_file {
                        out.insert(ResolvedImportTarget {
                            file: barrel.clone(),
                            via_reexport: None,
                        });
                    }
                }
            }
        }
    }
}

fn emit_cross_crate_lib_fallback(
    ctx: &ImportResolveCtx<'_>,
    crate_root: &str,
    via_reexport: &Option<(String, usize)>,
    out: &mut BTreeSet<ResolvedImportTarget>,
) {
    let lib_root = format!("{crate_root}::lib");
    if let Some(files) = ctx.index.rust_files_for_module(&lib_root) {
        for file in files {
            if file.as_str() != ctx.from_file {
                out.insert(ResolvedImportTarget {
                    file: file.clone(),
                    via_reexport: via_reexport.clone(),
                });
            }
        }
    }
}

fn resolve_final_rust_target(
    ctx: &ImportResolveCtx<'_>,
    resolved: &str,
    crate_root: &str,
    scope: RustTargetScope,
    cross_crate: bool,
) -> RustTargetMatch {
    if resolved == crate_root {
        if cross_crate {
            let lib_root = format!("{crate_root}::lib");
            if let Some(files) = ctx.index.rust_files_for_module(&lib_root) {
                let targets: Vec<String> = files
                    .iter()
                    .filter(|f| f.as_str() != ctx.from_file)
                    .cloned()
                    .collect();
                if !targets.is_empty() {
                    return RustTargetMatch::External(targets);
                }
            }
        }
        return RustTargetMatch::None;
    }

    // 1. Module-path file match.
    match resolve_rust_module_targets(ctx, resolved, crate_root, scope, cross_crate) {
        RustTargetMatch::External(targets) => return RustTargetMatch::External(targets),
        RustTargetMatch::SelfOnly => return RustTargetMatch::SelfOnly,
        RustTargetMatch::None => {}
    }

    // 2. Symbol-level fallback (direct).
    match resolve_rust_symbol_targets(ctx, resolved, crate_root, scope, cross_crate) {
        RustTargetMatch::External(targets) => return RustTargetMatch::External(targets),
        RustTargetMatch::SelfOnly => return RustTargetMatch::SelfOnly,
        RustTargetMatch::None => {}
    }

    // 3. Symbol-level fallback under workspace member `::lib` / `::main` root files.
    if crate_root != "crate"
        && let Some(rel) = resolved
            .strip_prefix(crate_root)
            .and_then(|s| s.strip_prefix("::"))
    {
        let root_files: &[&str] = if cross_crate || scope == RustTargetScope::Lib {
            &["lib"]
        } else if scope == RustTargetScope::Bin {
            &["main"]
        } else if ctx.index.rust_crate_has_lib(crate_root) {
            &["lib"]
        } else {
            &["lib", "main"]
        };

        for root_file in root_files {
            let root_mod = format!("{crate_root}::{root_file}");
            let root_resolved = format!("{root_mod}::{rel}");
            match resolve_rust_symbol_targets(ctx, &root_resolved, &root_mod, scope, cross_crate) {
                RustTargetMatch::External(targets) => return RustTargetMatch::External(targets),
                RustTargetMatch::SelfOnly => return RustTargetMatch::SelfOnly,
                RustTargetMatch::None => {}
            }
        }
    }

    RustTargetMatch::None
}

fn target_scope_allows(
    caller_scope: RustTargetScope,
    entry_scope: RustTargetScope,
    crate_root: &str,
    index: &SymbolIndex,
    cross_crate: bool,
) -> bool {
    if cross_crate {
        return matches!(entry_scope, RustTargetScope::Lib | RustTargetScope::Shared);
    }
    match caller_scope {
        RustTargetScope::Lib => {
            matches!(entry_scope, RustTargetScope::Lib | RustTargetScope::Shared)
        }
        RustTargetScope::Bin => {
            matches!(entry_scope, RustTargetScope::Bin | RustTargetScope::Shared)
        }
        RustTargetScope::Shared => {
            if index.rust_crate_has_lib(crate_root) {
                matches!(entry_scope, RustTargetScope::Lib | RustTargetScope::Shared)
            } else {
                true
            }
        }
    }
}

fn file_matches_scope(
    file: &str,
    crate_root: &str,
    scope: RustTargetScope,
    index: &SymbolIndex,
    cross_crate: bool,
) -> bool {
    let fscope = index.rust_effective_target_scope(file);
    target_scope_allows(scope, fscope, crate_root, index, cross_crate)
}

#[allow(clippy::too_many_arguments)]
fn collect_exported_names_in_module(
    index: &SymbolIndex,
    logical_mod: &str,
    crate_root: &str,
    scope: RustTargetScope,
    cross_crate: bool,
    depth: usize,
    visited: &mut BTreeSet<String>,
    out: &mut BTreeSet<String>,
) {
    if depth > MAX_REEXPORT_HOPS || !visited.insert(logical_mod.to_string()) {
        return;
    }
    if let Some(names) = index.rust_reexport_names_in(logical_mod) {
        for name in names {
            if index
                .rust_bindings_for(logical_mod, name)
                .is_some_and(|es| {
                    es.iter().any(|e| {
                        e.is_reexport
                            && target_scope_allows(
                                scope,
                                e.target_scope,
                                crate_root,
                                index,
                                cross_crate,
                            )
                    })
                })
            {
                out.insert(name.clone());
            }
        }
    }
    if let Some(globs) = index.rust_globs_for(logical_mod) {
        for entry in globs {
            if !entry.is_reexport
                || !target_scope_allows(scope, entry.target_scope, crate_root, index, cross_crate)
            {
                continue;
            }
            let entry_base = entry
                .raw_target
                .strip_suffix("::*")
                .unwrap_or(&entry.raw_target);
            let mut bases = Vec::new();
            let mut b_vis = BTreeSet::new();
            resolve_raw_start(
                index,
                entry_base,
                &entry.source_module,
                entry.target_scope,
                0,
                &mut b_vis,
                &mut bases,
            );
            for (next_mod, next_root, next_cross) in bases {
                if cross_crate && next_root != crate_root {
                    continue;
                }
                let next_scope = if next_cross {
                    RustTargetScope::Lib
                } else {
                    entry.target_scope
                };
                collect_exported_names_in_module(
                    index,
                    &next_mod,
                    &next_root,
                    next_scope,
                    cross_crate || next_cross,
                    depth + 1,
                    visited,
                    out,
                );
            }
        }
    }
}

fn has_local_child_or_symbol(
    index: &SymbolIndex,
    logical_mod: &str,
    name: &str,
    crate_root: &str,
    scope: RustTargetScope,
    cross_crate: bool,
) -> bool {
    let child_mod = format!("{logical_mod}::{name}");
    if index
        .rust_files_for_module(&child_mod)
        .is_some_and(|files| {
            files
                .iter()
                .any(|f| file_matches_scope(f, crate_root, scope, index, cross_crate))
        })
    {
        return true;
    }
    if index.rust_has_routing_module(&child_mod) || index.rust_has_inline_module(logical_mod, name)
    {
        return true;
    }
    if index
        .rust_routing_decl_scopes(logical_mod, name)
        .is_some_and(|scopes| {
            scopes
                .iter()
                .any(|&s| target_scope_allows(scope, s, crate_root, index, cross_crate))
        })
    {
        return true;
    }
    if has_concrete_decl(index, &child_mod, crate_root, scope, cross_crate) {
        return true;
    }
    if crate_root != "crate" && logical_mod == crate_root {
        let roots: &[&str] = if cross_crate || scope == RustTargetScope::Lib {
            &["lib"]
        } else if scope == RustTargetScope::Bin {
            &["main"]
        } else if index.rust_crate_has_lib(crate_root) {
            &["lib"]
        } else {
            &["lib", "main"]
        };
        for rf in roots {
            let root_child = format!("{crate_root}::{rf}::{name}");
            if has_concrete_decl(index, &root_child, crate_root, scope, cross_crate) {
                return true;
            }
        }
    }
    false
}

fn has_concrete_decl(
    index: &SymbolIndex,
    canonical: &str,
    crate_root: &str,
    scope: RustTargetScope,
    cross_crate: bool,
) -> bool {
    index.resolve(canonical).any(|s| {
        s.canonical_name_eq(canonical)
            && !s.is_import()
            && file_matches_scope(s.file.as_str(), crate_root, scope, index, cross_crate)
    })
}

#[allow(clippy::too_many_arguments)]
fn module_exports_or_declares(
    index: &SymbolIndex,
    logical_mod: &str,
    name: &str,
    crate_root: &str,
    scope: RustTargetScope,
    cross_crate: bool,
    depth: usize,
    visited: &mut BTreeSet<String>,
) -> bool {
    if depth > MAX_REEXPORT_HOPS || !visited.insert(logical_mod.to_string()) {
        return false;
    }
    if has_local_child_or_symbol(index, logical_mod, name, crate_root, scope, cross_crate) {
        return true;
    }
    if index
        .rust_bindings_for(logical_mod, name)
        .is_some_and(|entries| {
            entries.iter().any(|e| {
                e.is_reexport
                    && target_scope_allows(scope, e.target_scope, crate_root, index, cross_crate)
            })
        })
    {
        return true;
    }
    if let Some(globs) = index.rust_globs_for(logical_mod) {
        for entry in globs {
            if !entry.is_reexport
                || !target_scope_allows(scope, entry.target_scope, crate_root, index, cross_crate)
            {
                continue;
            }
            let entry_base = entry
                .raw_target
                .strip_suffix("::*")
                .unwrap_or(&entry.raw_target);
            let mut bases = Vec::new();
            let mut b_vis = BTreeSet::new();
            resolve_raw_start(
                index,
                entry_base,
                &entry.source_module,
                entry.target_scope,
                0,
                &mut b_vis,
                &mut bases,
            );
            for (next_mod, next_root, next_cross) in bases {
                let next_scope = if next_cross {
                    RustTargetScope::Lib
                } else {
                    entry.target_scope
                };
                if module_exports_or_declares(
                    index,
                    &next_mod,
                    name,
                    &next_root,
                    next_scope,
                    cross_crate || next_cross,
                    depth + 1,
                    visited,
                ) {
                    return true;
                }
            }
        }
    }
    false
}

fn resolve_rust_module_targets(
    ctx: &ImportResolveCtx<'_>,
    resolved: &str,
    stop_at: &str,
    scope: RustTargetScope,
    cross_crate: bool,
) -> RustTargetMatch {
    let mut candidate = resolved;
    while candidate != stop_at {
        let Some((parent, _)) = candidate.rsplit_once("::") else {
            break;
        };
        if let Some(files) = ctx.index.rust_files_for_module(candidate) {
            let mut saw_self = false;
            let mut targets = Vec::new();
            for file in files {
                if !file_matches_scope(file, stop_at, scope, ctx.index, cross_crate) {
                    continue;
                }
                if file.as_str() == ctx.from_file {
                    saw_self = true;
                } else {
                    targets.push(file.clone());
                }
            }
            if !targets.is_empty() {
                return RustTargetMatch::External(targets);
            }
            if saw_self || candidate == ctx.module_path {
                return RustTargetMatch::SelfOnly;
            }
        }
        candidate = parent;
    }
    RustTargetMatch::None
}

fn resolve_rust_symbol_targets(
    ctx: &ImportResolveCtx<'_>,
    start: &str,
    stop_at: &str,
    scope: RustTargetScope,
    cross_crate: bool,
) -> RustTargetMatch {
    let crate_root = rust_crate_root(stop_at);
    let mut candidate = start;
    while candidate != stop_at {
        let Some((parent, _)) = candidate.rsplit_once("::") else {
            break;
        };
        let mut saw_self = false;
        let mut external = BTreeSet::new();
        for span in ctx
            .index
            .resolve(candidate)
            .filter(|s| s.canonical_name_eq(candidate))
        {
            if !file_matches_scope(
                span.file.as_str(),
                crate_root,
                scope,
                ctx.index,
                cross_crate,
            ) {
                continue;
            }
            if span.file.as_str() == ctx.from_file {
                saw_self = true;
            } else {
                external.insert(span.file.to_string());
            }
        }
        if saw_self {
            return RustTargetMatch::SelfOnly;
        }
        if !external.is_empty() {
            return RustTargetMatch::External(external.into_iter().collect());
        }
        candidate = parent;
    }
    RustTargetMatch::None
}

/// Derive `(crate_ident, crate_root)` for a Rust workspace member module path such as
/// `"crates::ael-mcp::src::lib"` -> `Some(("ael_mcp", "crates::ael-mcp::src"))`.
///
/// Returns `None` for single-crate (`"crate"`) or non-`src` paths.
#[must_use]
pub(crate) fn workspace_crate_ident_and_root(module: &str) -> Option<(String, &str)> {
    let crate_root = rust_crate_root(module);
    let prefix = crate_root.strip_suffix("::src")?;
    let pkg = prefix.rsplit("::").next()?;
    (!pkg.is_empty()).then(|| (pkg.replace('-', "_"), crate_root))
}

/// Derive the crate-root module prefix for `from_module` (crate-internal visibility for `index.rs`).
#[must_use]
pub(crate) fn rust_crate_root_for(from_module: &str) -> &str {
    rust_crate_root(from_module)
}

/// Normalize a Rust module path to its logical key (stripping virtual workspace `::lib`/`::main`).
#[must_use]
pub(crate) fn logical_rust_module_key(from_module: &str) -> String {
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
    if let Some(pos) = from_module.find("::src::") {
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
#[must_use]
pub(crate) fn rust_module(path: &Path) -> String {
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

/// Normalize a `crate::` / `self::` / `super::` Rust import path relative to `from_module`.
#[must_use]
pub(crate) fn resolve_rust_path(raw: &str, from_module: &str) -> Option<String> {
    let crate_root = rust_crate_root(from_module);
    let logical = logical_rust_module(from_module, crate_root);
    let (first, rest) = raw.split_once("::").unwrap_or((raw, ""));
    match first {
        "crate" => Some(if rest.is_empty() {
            crate_root.to_string()
        } else {
            format!("{crate_root}::{rest}")
        }),
        "self" => Some(if rest.is_empty() {
            logical.into_owned()
        } else {
            format!("{logical}::{rest}")
        }),
        "super" => {
            let mut parent = logical.as_ref();
            let mut relative = raw;
            while let Some(suffix) = relative.strip_prefix("super::") {
                if parent == crate_root {
                    return None;
                }
                parent = parent.rsplit_once("::")?.0;
                relative = suffix;
            }
            if relative == "super" {
                if parent == crate_root {
                    return None;
                }
                parent = parent.rsplit_once("::")?.0;
                Some(parent.to_string())
            } else {
                Some(format!("{parent}::{relative}"))
            }
        }
        _ => None,
    }
}

fn qualify_in_type(enclosing_type: Option<&str>, name: &str) -> String {
    enclosing_type.map_or_else(|| name.to_string(), |ty| format!("{ty}::{name}"))
}

/// Walk ancestor nodes to verify `node` is a module/impl/trait-level item (not inside a function
/// body) and compute its enclosing inline module path, impl/trait type name, and whether it sits
/// under a `#[cfg(test)]` attribute or module.
fn rust_context(
    node: Node<'_>,
    src: &[u8],
    base_module: &str,
) -> Option<(String, Option<String>, bool)> {
    let mut mods = Vec::new();
    let mut enclosing_type = None;
    let mut in_cfg_test = has_cfg_test_attribute(node, src);
    let mut cur = node.parent();

    while let Some(parent) = cur {
        match parent.kind() {
            "source_file" => break,
            "declaration_list" => {
                if let Some(owner) = parent.parent() {
                    match owner.kind() {
                        "mod_item" => {
                            let mod_name =
                                owner.child_by_field_name("name")?.utf8_text(src).ok()?;
                            mods.push(mod_name);
                            if has_cfg_test_attribute(owner, src) {
                                in_cfg_test = true;
                            }
                            cur = owner.parent();
                            continue;
                        }
                        "impl_item" => {
                            if enclosing_type.is_none() {
                                enclosing_type = owner
                                    .child_by_field_name("type")
                                    .and_then(|n| extract_rust_type_ident(n, src));
                            }
                            if has_cfg_test_attribute(owner, src) {
                                in_cfg_test = true;
                            }
                            cur = owner.parent();
                            continue;
                        }
                        "trait_item" => {
                            if enclosing_type.is_none() {
                                enclosing_type = owner
                                    .child_by_field_name("name")
                                    .and_then(|n| n.utf8_text(src).ok())
                                    .map(str::to_owned);
                            }
                            if has_cfg_test_attribute(owner, src) {
                                in_cfg_test = true;
                            }
                            cur = owner.parent();
                            continue;
                        }
                        _ => return None,
                    }
                }
                return None;
            }
            _ => return None,
        }
    }

    mods.reverse();
    let module_path = if mods.is_empty() {
        base_module.to_string()
    } else {
        format!("{base_module}::{}", mods.join("::"))
    };
    Some((module_path, enclosing_type, in_cfg_test))
}

struct ExtractedRustImport<'a> {
    node: Node<'a>,
    raw_path: String,
    local_name: Option<String>,
}

fn rust_imports_detailed<'a>(
    node: Node<'a>,
    src: &[u8],
    prefix: &str,
    out: &mut Vec<ExtractedRustImport<'a>>,
) {
    match node.kind() {
        "scoped_use_list" => {
            let mut scoped = prefix.to_string();
            if let Some(path) = node.child_by_field_name("path")
                && let Ok(text) = path.utf8_text(src)
            {
                let compact: String = text.split_whitespace().collect();
                scoped.push_str(&compact);
                scoped.push_str("::");
            }
            if let Some(list) = node.child_by_field_name("list") {
                rust_imports_detailed(list, src, &scoped, out);
            }
        }
        "use_list" => {
            let mut cursor = node.walk();
            for item in node.named_children(&mut cursor) {
                if !matches!(item.kind(), "line_comment" | "block_comment") {
                    rust_imports_detailed(item, src, prefix, out);
                }
            }
        }
        "use_as_clause" => {
            let alias = node
                .child_by_field_name("alias")
                .and_then(|a| a.utf8_text(src).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s != "_");
            if let Some(path) = node.child_by_field_name("path") {
                let mut inner = Vec::new();
                rust_imports_detailed(path, src, prefix, &mut inner);
                for mut imp in inner {
                    imp.node = node;
                    imp.local_name = alias.clone();
                    out.push(imp);
                }
            }
        }
        "use_wildcard" => {
            if let Ok(text) = node.utf8_text(src) {
                let path: String = text.split_whitespace().collect();
                out.push(ExtractedRustImport {
                    node,
                    raw_path: format!("{prefix}{path}"),
                    local_name: Some("*".to_string()),
                });
            }
        }
        "self" if !prefix.is_empty() => {
            let trimmed = prefix.trim_end_matches("::").to_string();
            let local_name = trimmed
                .rsplit("::")
                .next()
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            out.push(ExtractedRustImport {
                node,
                raw_path: trimmed,
                local_name,
            });
        }
        _ => {
            if let Ok(text) = node.utf8_text(src) {
                let path: String = text.split_whitespace().collect();
                let raw_path = format!("{prefix}{path}");
                let local_name = if raw_path.ends_with("::*") || raw_path == "*" {
                    Some("*".to_string())
                } else {
                    raw_path
                        .rsplit("::")
                        .next()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                };
                out.push(ExtractedRustImport {
                    node,
                    raw_path,
                    local_name,
                });
            }
        }
    }
}

/// Walk a Rust AST to extract:
/// - function-local `use` statements (skipped by top-level `rust_context`),
/// - inline qualified paths (`scoped_identifier` / `scoped_type_identifier`), including paths inside
///   generic type arguments (`Allowed::<crate::tx::Secret>::new()`) and `<T as crate::tx::Trait>`,
/// - macro-argument `crate::`/`self::`/`super::` paths inside `token_tree`.
///
/// Skips attributes, `visibility_modifier` (`pub(in crate::...)`), `macro_definition`, comments,
/// `#[cfg(test)]` items/modules, and `#[test]` functions.
fn collect_rust_inline_and_body_imports(
    node: Node<'_>,
    src: &[u8],
    module_path: &str,
    in_fn_body: bool,
    seen: &mut BTreeSet<(String, String, usize)>,
    out: &mut SpanBuilder<'_>,
) {
    // Explicit work list: hostile sources nest arbitrarily deep (`((((...))))`), so this walk must
    // not recurse or it overflows the thread stack. Children are pushed in reverse to preserve
    // source order, and `Rc<str>` keeps the per-node module path a refcount bump.
    let mut stack: Vec<(Node<'_>, Rc<str>, bool)> = vec![(node, Rc::from(module_path), in_fn_body)];
    while let Some((node, module, in_fn_body)) = stack.pop() {
        let module_path = module.as_ref();
        match node.kind() {
            "attribute_item"
            | "inner_attribute_item"
            | "visibility_modifier"
            | "macro_definition"
            | "line_comment"
            | "block_comment" => continue,
            "mod_item" => {
                if has_cfg_test_attribute(node, src) {
                    continue;
                }
                if let Some(body) = node.child_by_field_name("body") {
                    let next_mod: Rc<str> = Rc::from(
                        node.child_by_field_name("name")
                            .and_then(|n| n.utf8_text(src).ok())
                            .map_or_else(
                                || module_path.to_string(),
                                |name| format!("{module_path}::{name}"),
                            ),
                    );
                    for child in named_child_nodes(body).into_iter().rev() {
                        stack.push((child, Rc::clone(&next_mod), false));
                    }
                }
                continue;
            }
            "function_item" => {
                if has_cfg_test_attribute(node, src) || has_test_attribute(node, src) {
                    continue;
                }
                let body_id = node.child_by_field_name("body").map(|b| b.id());
                for child in named_child_nodes(node).into_iter().rev() {
                    let child_in_body = in_fn_body || Some(child.id()) == body_id;
                    stack.push((child, Rc::clone(&module), child_in_body));
                }
                continue;
            }
            "impl_item" | "struct_item" | "enum_item" | "trait_item" | "type_item"
            | "const_item" | "static_item" => {
                if has_cfg_test_attribute(node, src) {
                    continue;
                }
            }
            "macro_invocation" => {
                if has_cfg_test_attribute(node, src) || is_non_code_rust_macro(node, src) {
                    continue;
                }
            }
            "use_declaration" => {
                if !in_fn_body || has_cfg_test_attribute(node, src) {
                    continue;
                }
                if let Some(arg) = node.child_by_field_name("argument") {
                    let mut imports = Vec::new();
                    rust_imports_detailed(arg, src, "", &mut imports);
                    for imp in imports {
                        let line = node.start_position().row + 1;
                        if seen.insert((module_path.to_string(), imp.raw_path.clone(), line)) {
                            out.push_import_in(
                                node,
                                module_path.to_string(),
                                imp.raw_path.clone(),
                                ImportRef::RustPath(imp.raw_path),
                                None,
                            );
                        }
                    }
                }
                continue;
            }
            "scoped_identifier" | "scoped_type_identifier" => {
                if let Some(path) = extract_scoped_rust_path(node, src)
                    && should_emit_inline_rust_path(&path)
                {
                    let line = node.start_position().row + 1;
                    if seen.insert((module_path.to_string(), path.clone(), line)) {
                        out.push_import_in(
                            node,
                            module_path.to_string(),
                            path.clone(),
                            ImportRef::RustPath(path),
                            None,
                        );
                    }
                }
                // Still descend into generic type arguments and `<T as Trait>` bracketed types so
                // `Allowed::<crate::tx::Secret>::new()` and `<T as crate::tx::Trait>::f` are caught
                // without re-emitting inner prefixes of this same scoped path.
                collect_nested_type_args(node, src, module_path, in_fn_body, seen, out);
                continue;
            }
            "token_tree" => {
                collect_token_tree_rust_paths(node, src, module_path, seen, out);
                continue;
            }
            _ => {}
        }

        for child in named_child_nodes(node).into_iter().rev() {
            stack.push((child, Rc::clone(&module), in_fn_body));
        }
    }
}

fn named_child_nodes(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn all_child_nodes(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

fn collect_nested_type_args(
    node: Node<'_>,
    src: &[u8],
    module_path: &str,
    in_fn_body: bool,
    seen: &mut BTreeSet<(String, String, usize)>,
    out: &mut SpanBuilder<'_>,
) {
    // Iterative pre-order walk: type-argument nesting follows AST depth, which is unbounded.
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        for child in named_child_nodes(node).into_iter().rev() {
            match child.kind() {
                "type_arguments" | "bracketed_type" => {
                    collect_rust_inline_and_body_imports(
                        child,
                        src,
                        module_path,
                        in_fn_body,
                        seen,
                        out,
                    );
                }
                "scoped_identifier"
                | "scoped_type_identifier"
                | "generic_type"
                | "generic_function" => stack.push(child),
                _ => {}
            }
        }
    }
}

fn extract_scoped_rust_path(node: Node<'_>, src: &[u8]) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    let mut leading_colons = false;
    let mut cur = node;
    loop {
        match cur.kind() {
            "scoped_identifier" | "scoped_type_identifier" => {
                let name = cur
                    .child_by_field_name("name")
                    .and_then(|n| n.utf8_text(src).ok())?
                    .trim();
                if !name.is_empty() {
                    parts.push(name);
                }
                match cur.child_by_field_name("path") {
                    Some(path) => cur = path,
                    None => {
                        let mut c = cur.walk();
                        if cur.children(&mut c).any(|ch| ch.kind() == "::") {
                            leading_colons = true;
                        }
                        break;
                    }
                }
            }
            "generic_type" => {
                cur = cur.child_by_field_name("type")?;
            }
            "identifier" | "type_identifier" | "crate" | "super" | "self" | "metavariable" => {
                let text = cur.utf8_text(src).ok()?.trim();
                if !text.is_empty() {
                    parts.push(text);
                }
                break;
            }
            _ => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    parts.reverse();
    let joined = parts.join("::");
    Some(if leading_colons {
        format!("::{joined}")
    } else {
        joined
    })
}

fn should_emit_inline_rust_path(path: &str) -> bool {
    let trimmed = path.strip_prefix("::").unwrap_or(path);
    let Some((first, rest)) = trimmed.split_once("::") else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    if matches!(first, "crate" | "super" | "self") {
        return true;
    }
    if path.starts_with("::") {
        return !matches!(first, "std" | "core" | "alloc");
    }
    // Emit lowercase crate-style prefixes (catching workspace inline paths like `ael_kcl::compile`)
    // while excluding Rust standard crates, primitive types, and uppercase type/enum paths.
    let starts_lower = first
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    if !starts_lower {
        return false;
    }
    !matches!(
        first,
        "std"
            | "core"
            | "alloc"
            | "bool"
            | "char"
            | "str"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "f32"
            | "f64"
    )
}

fn collect_token_tree_rust_paths(
    node: Node<'_>,
    src: &[u8],
    module_path: &str,
    seen: &mut BTreeSet<(String, String, usize)>,
    out: &mut SpanBuilder<'_>,
) {
    // Manual DFS with explicit frames: macro `token_tree`s nest arbitrarily deep, and a frame keeps
    // the parent scan position so nested trees are visited in source order without recursion.
    struct Frame<'tree> {
        children: Vec<Node<'tree>>,
        index: usize,
    }

    let mut stack = vec![Frame {
        children: all_child_nodes(node),
        index: 0,
    }];
    while let Some(frame) = stack.last_mut() {
        if frame.index >= frame.children.len() {
            stack.pop();
            continue;
        }
        let i = frame.index;
        frame.index += 1;
        let children = &frame.children;
        let ch = children[i];
        let mut resume_at = None;
        let mut descend = None;
        if ch.kind() == "token_tree" {
            let preceded_by_non_code_macro = i >= 2
                && children[i - 1].utf8_text(src).unwrap_or("").trim() == "!"
                && is_non_code_macro_name(children[i - 2].utf8_text(src).unwrap_or("").trim());
            if !preceded_by_non_code_macro {
                descend = Some(ch);
            }
        } else {
            let text = ch.utf8_text(src).unwrap_or("").trim();
            if matches!(text, "crate" | "self" | "super")
                && i + 2 < children.len()
                && children[i + 1].utf8_text(src).unwrap_or("").trim() == "::"
            {
                let mut path = text.to_string();
                let mut j = i + 1;
                while j + 1 < children.len()
                    && children[j].utf8_text(src).unwrap_or("").trim() == "::"
                {
                    let seg = children[j + 1].utf8_text(src).unwrap_or("").trim();
                    let is_ident = !seg.is_empty()
                        && seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                    if !is_ident {
                        break;
                    }
                    path.push_str("::");
                    path.push_str(seg);
                    j += 2;
                }
                if path.contains("::") {
                    let line = ch.start_position().row + 1;
                    if seen.insert((module_path.to_string(), path.clone(), line)) {
                        out.push_import_in(
                            ch,
                            module_path.to_string(),
                            path.clone(),
                            ImportRef::RustPath(path),
                            None,
                        );
                    }
                }
                resume_at = Some(j);
            }
        }
        if let Some(j) = resume_at
            && let Some(frame) = stack.last_mut()
        {
            frame.index = j;
        }
        if let Some(child) = descend {
            stack.push(Frame {
                children: all_child_nodes(child),
                index: 0,
            });
        }
    }
}

fn rust_signature(node: Node<'_>, src: &[u8]) -> Option<String> {
    if !matches!(node.kind(), "function_item" | "function_signature_item") {
        return brace_or_semi_signature(node, src, node.child_by_field_name("body"));
    }

    let mut omit_ranges = Vec::new();
    if let Some(params) = node.child_by_field_name("parameters") {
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

    omit_ranges.sort_unstable_by_key(|&(start, _)| start);
    let mut spliced = String::with_capacity(header.len());
    let mut cursor = 0usize;
    for (start, end) in omit_ranges {
        let Some(rel_start) = start.checked_sub(base) else {
            continue;
        };
        let Some(mut rel_end) = end.checked_sub(base) else {
            continue;
        };
        if rel_start < cursor || rel_end > header.len() {
            continue;
        }
        spliced.push_str(&header[cursor..rel_start]);
        let ws_len = header[rel_end..]
            .chars()
            .take_while(|c| c.is_whitespace())
            .map(char::len_utf8)
            .sum::<usize>();
        rel_end += ws_len;
        cursor = rel_end;
    }
    spliced.push_str(&header[cursor..]);

    let cleaned = normalize_whitespace(&spliced);
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Collect byte spans of local by-value `mut` binding modifiers (`mut self`, `mut x: T`,
/// `(mut a, b): (T, U)`, `ref mut x: T`) that do not affect a Rust function's public ABI/API.
/// Preserves reference/pointer mutability (`&mut self`, `&'a mut self`, `x: &mut T`, `x: *mut T`).
fn collect_by_value_mut_bindings(params: Node<'_>, out: &mut Vec<(usize, usize)>) {
    let mut cursor = params.walk();
    for child in params.named_children(&mut cursor) {
        match child.kind() {
            "self_parameter" => {
                let mut sc = child.walk();
                let is_ref = child.children(&mut sc).any(|c| c.kind() == "&");
                if !is_ref {
                    let mut mc = child.walk();
                    for part in child.children(&mut mc) {
                        if matches!(part.kind(), "mutable_specifier" | "mut") {
                            out.push((part.start_byte(), part.end_byte()));
                        }
                    }
                }
            }
            "parameter" => {
                let mut pc = child.walk();
                for part in child.children(&mut pc) {
                    if matches!(part.kind(), "mutable_specifier" | "mut") {
                        out.push((part.start_byte(), part.end_byte()));
                    }
                }
                if let Some(pattern) = child.child_by_field_name("pattern") {
                    collect_pattern_mut_tokens(pattern, out);
                }
            }
            _ => {}
        }
    }
}

fn collect_pattern_mut_tokens(node: Node<'_>, out: &mut Vec<(usize, usize)>) {
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        if matches!(node.kind(), "mut_pattern" | "ref_pattern") {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if matches!(child.kind(), "mutable_specifier" | "mut") {
                    out.push((child.start_byte(), child.end_byte()));
                }
            }
        }
        stack.extend(named_child_nodes(node).into_iter().rev());
    }
}

fn is_non_code_rust_macro(node: Node<'_>, src: &[u8]) -> bool {
    let Some(mac) = node.child_by_field_name("macro") else {
        return false;
    };
    let Ok(raw) = mac.utf8_text(src) else {
        return false;
    };
    let name = raw.rsplit("::").next().unwrap_or(raw).trim();
    is_non_code_macro_name(name)
}

fn is_non_code_macro_name(name: &str) -> bool {
    matches!(
        name,
        "stringify"
            | "concat"
            | "include_str"
            | "include_bytes"
            | "env"
            | "option_env"
            | "file"
            | "line"
            | "column"
            | "module_path"
            | "compile_error"
            | "cfg"
            | "cfg_attr"
    )
}

/// Extract top-level external `mod <name>;` declarations (without inline bodies) from a Rust crate
/// root (`lib.rs` or `main.rs`) for Cargo target membership tracking.
#[must_use]
pub(crate) fn extract_rust_external_mod_decls(source: &str) -> BTreeSet<String> {
    let mut mods = BTreeSet::new();
    let Some(tree) = crate::query::parse_tree(&tree_sitter_rust::LANGUAGE.into(), source) else {
        return mods;
    };
    let src = source.as_bytes();
    let root = tree.root_node();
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
#[must_use]
pub(crate) fn extract_rust_used_idents(source: &str) -> BTreeSet<String> {
    let mut idents = BTreeSet::new();
    let Some(tree) = crate::query::parse_tree(&tree_sitter_rust::LANGUAGE.into(), source) else {
        return idents;
    };
    collect_used_rust_idents(tree.root_node(), source.as_bytes(), &mut idents);
    idents
}

fn collect_used_rust_idents(node: Node<'_>, src: &[u8], out: &mut BTreeSet<String>) {
    // Iterative pre-order walk over an unbounded-depth AST.
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        match node.kind() {
            "use_declaration"
            | "attribute_item"
            | "inner_attribute_item"
            | "visibility_modifier"
            | "macro_definition"
            | "line_comment"
            | "block_comment"
            | "string_literal"
            | "raw_string_literal" => continue,
            "function_item" => {
                if has_cfg_test_attribute(node, src) || has_test_attribute(node, src) {
                    continue;
                }
            }
            "mod_item" | "impl_item" | "struct_item" | "enum_item" | "trait_item" | "type_item"
            | "const_item" | "static_item" => {
                if has_cfg_test_attribute(node, src) {
                    continue;
                }
            }
            "macro_invocation" => {
                if has_cfg_test_attribute(node, src) || is_non_code_rust_macro(node, src) {
                    continue;
                }
            }
            "identifier" | "type_identifier" => {
                // Skip qualified tail segments (`foo::Secret` is not an unqualified wildcard
                // reference) and item declaration names (`struct Secret;` declares locally rather
                // than referencing the wildcard import).
                if let Some(parent) = node.parent() {
                    if matches!(
                        parent.kind(),
                        "scoped_identifier" | "scoped_type_identifier"
                    ) && parent.child_by_field_name("name").map(|n| n.id()) == Some(node.id())
                    {
                        continue;
                    }
                    if matches!(
                        parent.kind(),
                        "struct_item"
                            | "enum_item"
                            | "trait_item"
                            | "type_item"
                            | "function_item"
                            | "const_item"
                            | "static_item"
                            | "mod_item"
                    ) && parent.child_by_field_name("name").map(|n| n.id()) == Some(node.id())
                    {
                        continue;
                    }
                }
                if let Ok(text) = node.utf8_text(src) {
                    let t = text.trim();
                    if !t.is_empty() {
                        out.insert(t.to_string());
                    }
                }
                continue;
            }
            _ => {}
        }
        stack.extend(named_child_nodes(node).into_iter().rev());
    }
}

fn has_cfg_test_attribute(mut node: Node<'_>, src: &[u8]) -> bool {
    while let Some(previous) = node.prev_named_sibling() {
        match previous.kind() {
            "attribute_item" => {
                if let Ok(raw) = previous.utf8_text(src)
                    && cfg_attr_is_test_only(raw)
                {
                    return true;
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        node = previous;
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TriBool {
    False,
    True,
    Maybe,
}

/// Evaluate a `#[cfg(...)]` attribute under `test = false` (all other predicates unknown) using
/// exact 3-valued boolean logic; returns `true` iff the item is provably impossible to compile
/// outside `cfg(test)`.
fn cfg_attr_is_test_only(raw: &str) -> bool {
    let compact: String = raw.split_whitespace().collect();
    let Some(inner) = compact
        .strip_prefix("#[cfg(")
        .and_then(|s| s.strip_suffix(")]"))
    else {
        return false;
    };
    eval_cfg_expr(inner) == TriBool::False
}

fn eval_cfg_expr(expr: &str) -> TriBool {
    let expr = expr.trim();
    if expr == "test" {
        return TriBool::False;
    }
    if let Some(inner) = expr.strip_prefix("not(").and_then(|s| s.strip_suffix(')')) {
        return match eval_cfg_expr(inner) {
            TriBool::False => TriBool::True,
            TriBool::True => TriBool::False,
            TriBool::Maybe => TriBool::Maybe,
        };
    }
    if let Some(inner) = expr.strip_prefix("all(").and_then(|s| s.strip_suffix(')')) {
        let mut all_true = true;
        for arg in split_cfg_args(inner) {
            match eval_cfg_expr(arg) {
                TriBool::False => return TriBool::False,
                TriBool::Maybe => all_true = false,
                TriBool::True => {}
            }
        }
        return if all_true {
            TriBool::True
        } else {
            TriBool::Maybe
        };
    }
    if let Some(inner) = expr.strip_prefix("any(").and_then(|s| s.strip_suffix(')')) {
        let args = split_cfg_args(inner);
        if args.is_empty() {
            return TriBool::False;
        }
        let mut all_false = true;
        for arg in args {
            match eval_cfg_expr(arg) {
                TriBool::True => return TriBool::True,
                TriBool::Maybe => all_false = false,
                TriBool::False => {}
            }
        }
        return if all_false {
            TriBool::False
        } else {
            TriBool::Maybe
        };
    }
    TriBool::Maybe
}

fn split_cfg_args(input: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut start = 0usize;
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                in_str = !in_str;
            }
            b'\\' if in_str => {
                i += 1;
            }
            b'(' if !in_str => depth += 1,
            b')' if !in_str => depth = depth.saturating_sub(1),
            b',' if !in_str && depth == 0 => {
                let seg = input[start..i].trim();
                if !seg.is_empty() {
                    parts.push(seg);
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let tail = input[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn has_test_attribute(mut node: Node<'_>, src: &[u8]) -> bool {
    while let Some(previous) = node.prev_named_sibling() {
        match previous.kind() {
            "attribute_item" => {
                if previous
                    .named_child(0)
                    .and_then(|attr| attr.named_child(0))
                    .map(|path| path.child_by_field_name("name").unwrap_or(path))
                    .is_some_and(|name| name.utf8_text(src) == Ok("test"))
                {
                    return true;
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        node = previous;
    }
    false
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
