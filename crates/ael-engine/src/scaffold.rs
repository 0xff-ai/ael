//! Zero-cliff starter `.ael/system.k` scaffolding derived from a live [`SymbolIndex`] scan.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use ael_ast::paths::dir_of;
use ael_ast::paths::escape_glob_path;
use ael_ast::{LanguageId, SymbolIndex, normalize_repo_path, repo_source_files};
use ael_kcl::{InitReport, KclError, init_workspace_with_ignores};
use ael_model::PackId;
use anyhow::{Context, Result};

use crate::bound::BoundWorkspace;
use crate::drift::effective_ignore_filter;
use crate::scan::{
    BoundaryImports, find_entrypoints, record_boundary_import, reverse_one_way_edges,
};

const MAX_SCAFFOLD_COMPONENTS: usize = 24;
const MIN_CHILD_CLUSTER_LINES: usize = 500;
/// Directories `ael init --from-scan` adds to `[ael] ignore` when they exist.
pub(crate) const AUTO_IGNORE_DIRS: &[&str] = &[
    "deps",
    "fixtures",
    "gen",
    "generated",
    "testdata",
    "third_party",
];

const KCL_RESERVED_KEYWORDS: &[&str] = &[
    "all",
    "and",
    "any",
    "as",
    "assert",
    "check",
    "elif",
    "else",
    "false",
    "filter",
    "final",
    "for",
    "if",
    "import",
    "in",
    "is",
    "lambda",
    "map",
    "mixin",
    "none",
    "not",
    "or",
    "protocol",
    "rule",
    "schema",
    "true",
    "type",
    "undefined",
];

const CONTAINER_DIRS: &[&str] = &[
    "app",
    "apps",
    "client",
    "cmd",
    "components",
    "core",
    "crates",
    "internal",
    "lib",
    "libs",
    "modules",
    "packages",
    "pkg",
    "server",
    "services",
    "src",
];

struct ScaffoldGroup<'a> {
    label: String,
    globs: BTreeSet<String>,
    files: Vec<&'a str>,
    total_lines: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScaffoldComponent {
    id: String,
    label: String,
    globs: Vec<String>,
    file_count: usize,
    total_lines: usize,
    parent: Option<String>,
    uses: BTreeSet<String>,
    forbids: BTreeSet<String>,
    candidate_forbids: BTreeSet<String>,
}

impl ScaffoldComponent {
    fn has_forbids(&self) -> bool {
        !self.forbids.is_empty() || !self.candidate_forbids.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScaffoldOperation {
    component: String,
    id: String,
    symbol: String,
    file: String,
    test_file: String,
}

/// Planned starter `.ael/system.k` component layout derived from an indexed repository.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ScaffoldPlan {
    components: Vec<ScaffoldComponent>,
    operations: Vec<ScaffoldOperation>,
}

impl ScaffoldPlan {
    /// Group indexed production files into starter subsystems and large child directories.
    /// Infer `uses` edges and candidate boundaries from resolved imports.
    fn from_index(index: &SymbolIndex) -> Self {
        let file_lines = index.file_line_counts();
        let groups = Self::cap_groups(Self::group_indexed_files(index, &file_lines));
        Self::build_components(index, groups, &file_lines)
    }

    fn render_workspace(&self, include_forbids: bool) -> String {
        let mut out = Self::starter_header();
        if self.components.is_empty() {
            out.push_str(
                "ael.Component(\"core\") {\n    title = \"Core\"\n    statement = \"Starter root component.\"\n}\n",
            );
            return out;
        }

        for cmp in &self.components {
            let title = escape_kcl_str(&cmp.label);
            let file_word = if cmp.file_count == 1 { "file" } else { "files" };
            let statement = escape_kcl_str(&format!(
                "{} ({} {file_word}, {} LOC).",
                cmp.label, cmp.file_count, cmp.total_lines
            ));
            let _ = writeln!(out, "ael.Component(\"{}\") {{", cmp.id);
            let _ = writeln!(out, "    title = \"{title}\"");
            let _ = writeln!(out, "    statement = \"{statement}\"");
            if let Some(parent) = &cmp.parent {
                let _ = writeln!(out, "    parent = ref.component(\"{parent}\")");
            }
            if !cmp.uses.is_empty() {
                let refs_list: Vec<String> = cmp
                    .uses
                    .iter()
                    .map(|u| format!("ref.component(\"{u}\")"))
                    .collect();
                let _ = writeln!(out, "    uses = [{}]", refs_list.join(", "));
            }
            if include_forbids && !cmp.forbids.is_empty() {
                out.push_str("    forbids = [\n");
                for target in &cmp.forbids {
                    let _ = writeln!(
                        out,
                        "        ael.Forbid(ref.component(\"{target}\")) {{ reason = \"Observed imports flow toward {id}.\" }},",
                        id = cmp.id
                    );
                }
                out.push_str("    ]\n");
            }
            if !cmp.candidate_forbids.is_empty() {
                out.push_str("    # Candidate forbids\n    # forbids = [\n");
                for target in &cmp.candidate_forbids {
                    let _ = writeln!(
                        out,
                        "    #     ael.Forbid(ref.component(\"{target}\")) {{ reason = \"Imports should flow toward {id}.\" }},",
                        id = cmp.id
                    );
                }
                out.push_str("    # ]\n");
            }
            out.push_str("}\n\n");
        }

        for cmp in &self.components {
            let globs_lit: Vec<String> = cmp
                .globs
                .iter()
                .map(|g| format!("impl.glob(\"{}\")", escape_kcl_str(g)))
                .collect();
            let _ = writeln!(out, "impl.Bind(ref.component(\"{}\")) {{", cmp.id);
            let _ = writeln!(out, "    owns = [{}]", globs_lit.join(", "));
            out.push_str("}\n\n");
        }
        for op in &self.operations {
            let component = &op.component;
            let id = &op.id;
            let symbol = escape_kcl_str(&op.symbol);
            let file = escape_kcl_str(&op.file);
            let test = escape_kcl_str(&op.test_file);
            let _ = writeln!(
                out,
                "ael.Operation(ref.component(\"{component}\"), \"{id}\") {{\n    title = \"{symbol}\"\n    statement = \"Public entrypoint {symbol}.\"\n}}\n"
            );
            let _ = writeln!(
                out,
                "impl.Bind(ref.component(\"{component}\").operation(\"{id}\")) {{\n    code = [impl.symbol(\"{symbol}\", file = \"{file}\")]\n    verified_by = [impl.file(\"{test}\")]\n}}\n"
            );
        }
        out
    }

    fn starter_header() -> String {
        let mut out = String::new();
        out.push_str("# Starter AEL system map scaffolded by `ael init --from-scan`.\n");
        out.push_str("# Next steps:\n");
        out.push_str("#   1. Run `ael check && ael map` to view the live map.\n");
        out.push_str(
            "#   2. Preserve scaffolded active `forbids`, `Operation` anchors, and `verified_by`\n",
        );
        out.push_str("#      when refining or splitting into subsystem files (drop only if genuinely wrong),\n");
        out.push_str("#      promote valid commented candidate `forbids`, and add `Invariant`/`State`/`Decision` entities.\n");
        out.push_str("#   3. Keep directory/wildcard `owns` globs on extensible trees (avoid\n");
        out.push_str("#      enumerating every subfolder) so new sibling folders stay owned.\n\n");
        out.push_str("import ael\nimport ael.impl\nimport ael.ref\n\n");
        out
    }

    fn group_indexed_files<'a>(
        index: &'a SymbolIndex,
        file_lines: &BTreeMap<&str, usize>,
    ) -> Vec<ScaffoldGroup<'a>> {
        let mut groups = BTreeMap::new();
        for file in index.files() {
            let group_key = subsystem_group_for_file(file);
            let glob = if group_key == "." {
                "*".to_string()
            } else if group_key == dir_of(file) && !group_key.contains('/') {
                format!("{}/*", escape_glob_path(group_key))
            } else {
                format!("{}/**", escape_glob_path(group_key))
            };
            let lines = file_lines.get(file).copied().unwrap_or(1);
            let entry = groups.entry(group_key).or_insert_with(|| ScaffoldGroup {
                label: group_key.to_owned(),
                globs: BTreeSet::new(),
                files: Vec::new(),
                total_lines: 0,
            });
            entry.globs.insert(glob);
            entry.files.push(file);
            entry.total_lines += lines;
        }
        groups.into_values().collect()
    }

    fn cap_groups(mut groups: Vec<ScaffoldGroup<'_>>) -> Vec<ScaffoldGroup<'_>> {
        if groups.len() > MAX_SCAFFOLD_COMPONENTS {
            groups.sort_by(|a, b| {
                b.total_lines
                    .cmp(&a.total_lines)
                    .then_with(|| a.label.cmp(&b.label))
            });
            let overflow = groups.split_off(MAX_SCAFFOLD_COMPONENTS - 1);
            let mut other = ScaffoldGroup {
                label: "other".to_string(),
                globs: BTreeSet::new(),
                files: Vec::new(),
                total_lines: 0,
            };
            for grp in overflow {
                other.globs.extend(grp.globs);
                other.files.extend(grp.files);
                other.total_lines += grp.total_lines;
            }
            groups.push(other);
        }
        groups.sort_by(|a, b| a.label.cmp(&b.label));
        groups
    }

    fn build_components(
        index: &SymbolIndex,
        groups: Vec<ScaffoldGroup<'_>>,
        file_lines: &BTreeMap<&str, usize>,
    ) -> Self {
        let mut used_ids = BTreeSet::new();
        let mut file_owners: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        let mut components = Vec::new();
        let entrypoints = find_entrypoints(index, |_| true);
        let paired_directories: BTreeSet<_> = entrypoints
            .iter()
            .filter(|entry| entry.test.is_some())
            .map(|entry| dir_of(&entry.file))
            .collect();

        for group in groups {
            let root = components.len();
            let id = allocate_component_id(&group.label, &mut used_ids);
            // A recursive glob already covers direct children of the same directory.
            let globs = group
                .globs
                .iter()
                .filter(|pat| {
                    !pat.strip_suffix("/*")
                        .is_some_and(|prefix| group.globs.contains(&format!("{prefix}/**")))
                })
                .cloned()
                .collect();
            components.push(ScaffoldComponent {
                id,
                label: group.label,
                globs,
                file_count: group.files.len(),
                total_lines: group.total_lines,
                parent: None,
                uses: BTreeSet::new(),
                forbids: BTreeSet::new(),
                candidate_forbids: BTreeSet::new(),
            });

            let mut clusters: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
            for file in &group.files {
                let directory = dir_of(file);
                if directory != subsystem_group_for_file(file) {
                    let (files, lines) = clusters.entry(directory).or_default();
                    *files += 1;
                    *lines += file_lines.get(file).copied().unwrap_or(1);
                }
            }

            // Directory order visits ancestors before their descendants.
            let mut children = BTreeMap::new();
            for (directory, (file_count, total_lines)) in clusters {
                if total_lines <= MIN_CHILD_CLUSTER_LINES && !paired_directories.contains(directory)
                {
                    continue;
                }
                let parent = directory_ancestors(directory)
                    .find_map(|dir| children.get(dir).copied())
                    .unwrap_or(root);
                let child = components.len();
                children.insert(directory, child);
                components.push(ScaffoldComponent {
                    id: allocate_component_id(directory, &mut used_ids),
                    label: directory.to_owned(),
                    globs: vec![format!("{}/**", escape_glob_path(directory))],
                    file_count,
                    total_lines,
                    parent: Some(components[parent].id.clone()),
                    uses: BTreeSet::new(),
                    forbids: BTreeSet::new(),
                    candidate_forbids: BTreeSet::new(),
                });
            }

            for file in group.files {
                let owners = directory_ancestors(file)
                    .filter_map(|dir| children.get(dir).copied())
                    .chain(std::iter::once(root))
                    .collect();
                file_owners.insert(file, owners);
            }
        }

        let mut imports = BoundaryImports::new();
        for (file, owners) in &file_owners {
            for span in index.file_imports(file) {
                for target_file in index.resolve_import_targets(span) {
                    let norm = normalize_repo_path(&target_file);
                    let Some(target_owners) = file_owners.get(norm.as_ref()) else {
                        continue;
                    };
                    let target_id = components[target_owners[0]].id.clone();
                    for &src in owners {
                        if !target_owners.contains(&src) {
                            components[src].uses.insert(target_id.clone());
                        }
                        if dir_of(file) == "."
                            || dir_of(&norm) == "."
                            || target_owners.contains(&src)
                        {
                            continue;
                        }
                        for &dst in target_owners {
                            if !owners.contains(&dst) {
                                record_boundary_import(
                                    &mut imports,
                                    file,
                                    &components[src].id,
                                    &components[dst].id,
                                );
                            }
                        }
                    }
                }
            }
        }

        let component_positions: BTreeMap<_, _> = components
            .iter()
            .enumerate()
            .map(|(position, component)| (component.id.clone(), position))
            .collect();
        let is_within = |child: &str, ancestor: &str| {
            let mut current = Some(child);
            while let Some(id) = current {
                if id == ancestor {
                    return true;
                }
                current = components[component_positions[id]].parent.as_deref();
            }
            false
        };
        let candidates = reverse_one_way_edges(&imports);
        let active: Vec<_> = candidates
            .iter()
            .filter(|edge| {
                // A single call site is enough to place the narrowest boundary it reaches.
                imports[&edge.to][&edge.from].len() > 1
                    || !candidates.iter().any(|other| {
                        other != *edge
                            && is_within(&other.from, &edge.from)
                            && is_within(&other.to, &edge.to)
                    })
            })
            .collect();

        let mut accepted = Vec::new();
        let mut suggestions = Vec::new();
        for edge in &candidates {
            if active.iter().any(|other| {
                *other != edge
                    && is_within(&edge.from, &other.from)
                    && is_within(&edge.to, &other.to)
            }) {
                continue;
            }
            if active.contains(&edge) {
                accepted.push(edge);
            } else if components[component_positions[&edge.from]].parent.is_none()
                && components[component_positions[&edge.to]].parent.is_none()
            {
                suggestions.push(edge);
            }
        }
        for edge in accepted {
            components[component_positions[&edge.from]]
                .forbids
                .insert(edge.to.clone());
        }
        for edge in suggestions {
            components[component_positions[&edge.from]]
                .candidate_forbids
                .insert(edge.to.clone());
        }

        let mut used_operations = BTreeMap::<_, BTreeSet<String>>::new();
        let mut bound_files = BTreeSet::new();
        let mut operations = Vec::new();
        for entry in &entrypoints {
            let Some(test) = &entry.test else {
                continue;
            };
            let component = &components[file_owners[entry.file.as_str()][0]].id;
            if !index
                .file(&entry.file)
                .iter()
                .any(|span| span.qualified == entry.symbol && span.kind().is_callable())
                || !bound_files.insert(entry.file.as_str())
            {
                continue;
            }
            let ids = used_operations.entry(component).or_default();
            operations.push(ScaffoldOperation {
                component: component.clone(),
                id: allocate_component_id(&entry.symbol, ids),
                symbol: entry.symbol.clone(),
                file: entry.file.clone(),
                test_file: test.file.clone(),
            });
        }
        components.sort_by(|a, b| a.id.cmp(&b.id));
        Self {
            components,
            operations,
        }
    }
    fn verify_forbids(&mut self, bound: &BoundWorkspace<'_>) {
        let mut observed = BoundaryImports::new();
        let candidates: BTreeSet<_> = self
            .components
            .iter()
            .filter(|component| component.has_forbids())
            .map(|component| component.id.as_str())
            .collect();
        for file in bound.index().files() {
            let sources: BTreeSet<_> = bound
                .file_components(file)
                .iter()
                .flat_map(|owner| bound.graph().component_ancestors(owner))
                .filter(|owner| candidates.contains(owner.id.as_str()))
                .collect();
            if sources.is_empty() {
                continue;
            }
            for import in bound.index().file_imports(file) {
                for target in bound
                    .import_components(import)
                    .keys()
                    .flat_map(|target| bound.graph().component_ancestors(target))
                {
                    for source in &sources {
                        record_boundary_import(
                            &mut observed,
                            file,
                            source.id.as_str(),
                            target.id.as_str(),
                        );
                    }
                }
            }
        }
        for component in &mut self.components {
            if let Some(targets) = observed.get(&component.id) {
                component
                    .forbids
                    .retain(|target| !targets.contains_key(target));
                component
                    .candidate_forbids
                    .retain(|target| !targets.contains_key(target));
            }
        }
    }
}

/// Map a normalized repo-relative file path to its coarse subsystem directory label, matching
/// [`ScaffoldPlan`]'s two-segment container grouping (e.g. `src/adapter/bun/index.ts` ->
/// `src/adapter`, `crates/ael-engine/src/scan.rs` -> `crates/ael-engine`, `src/lib.rs` -> `src`).
pub(crate) fn subsystem_group_for_file(file: &str) -> &str {
    let Some((first, rest)) = file.split_once('/') else {
        return ".";
    };
    if CONTAINER_DIRS.contains(&first)
        && let Some((second, _)) = rest.split_once('/')
    {
        return &file[..first.len() + 1 + second.len()];
    }
    first
}

fn directory_ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |path| path.rsplit_once('/').map(|(dir, _)| dir)).skip(1)
}

pub(crate) fn suggested_ignore_for_path(file: &str) -> Option<String> {
    if let Some(directory) = directory_ancestors(file)
        .filter(|dir| AUTO_IGNORE_DIRS.contains(&dir.rsplit('/').next().unwrap()))
        .last()
    {
        return Some(format!("{}/**", escape_glob_path(directory)));
    }
    let filename = file.rsplit('/').next().unwrap();
    let is_tool_config = filename.rsplit_once('.').is_some_and(|(stem, ext)| {
        matches!(
            stem,
            "vite.config" | "vitest.config" | "eslint.config" | ".eslintrc"
        ) && LanguageId::TypeScript.extensions().contains(&ext)
    });
    (filename.ends_with(".d.ts") || is_tool_config).then(|| escape_glob_path(file))
}

/// Scaffold a fresh `.ael/` workspace (`kcl.mod`, `.gitignore`, `.gen/`, and a compiling starter
/// `.ael/system.k`) derived from an AST scan of `repo_root`.
///
/// Adds fixture and generated directories, TypeScript declaration files, and supported Vite,
/// Vitest, and ESLint config files to `[ael] ignore` alongside `extra_ignores`. These paths are
/// excluded from the scaffolded component plan.
///
/// Refuses cleanly to overwrite an existing `.ael/kcl.mod` or `.ael/system.k`.
///
/// # Errors
/// Returns an error if `.ael/kcl.mod` or `.ael/system.k` already exists, or if writing files fails.
pub fn init_workspace_from_scan(
    repo_root: &Path,
    name: Option<&str>,
    packs: &[PackId],
    extra_ignores: &[String],
) -> Result<InitReport> {
    let ael_dir = repo_root.join(".ael");
    let manifest_path = ael_dir.join("kcl.mod");
    if manifest_path.exists() {
        return Err(KclError::InitConflict(manifest_path).into());
    }
    let system_path = ael_dir.join("system.k");
    if system_path.exists() {
        return Err(KclError::InitConflict(system_path).into());
    }

    let mut manifest_ignores: BTreeSet<String> = extra_ignores
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    for dir in AUTO_IGNORE_DIRS {
        if repo_root.join(dir).is_dir() {
            manifest_ignores.insert(format!("{dir}/**"));
        }
    }

    let initial_filter =
        effective_ignore_filter(&manifest_ignores.iter().cloned().collect::<Vec<_>>());
    manifest_ignores.extend(
        repo_source_files(repo_root)
            .into_iter()
            .filter(|file| !initial_filter.is_ignored(file))
            .filter_map(|file| suggested_ignore_for_path(&file)),
    );
    let manifest_ignores: Vec<_> = manifest_ignores.into_iter().collect();
    let filter = effective_ignore_filter(&manifest_ignores);
    let index = SymbolIndex::build(repo_root, filter.patterns());

    let mut report = init_workspace_with_ignores(repo_root, name, packs, &manifest_ignores)?;
    let mut plan = ScaffoldPlan::from_index(&index);
    let write_system = |content: String| {
        fs::write(&system_path, content)
            .with_context(|| format!("writing {}", system_path.display()))
    };
    if plan.components.iter().any(ScaffoldComponent::has_forbids) {
        // Use the checker's ownership and import resolver, including its on-disk fallback for
        // relative imports to files outside the production index.
        write_system(plan.render_workspace(false))?;
        let workspace = ael_kcl::load_workspace(repo_root)?;
        let bound =
            BoundWorkspace::new(repo_root, &workspace.graph, &index).with_path_ignore(&filter);
        plan.verify_forbids(&bound);
    }
    write_system(plan.render_workspace(true))?;

    report.created_files.push(system_path);
    Ok(report)
}

fn allocate_component_id(label: &str, used: &mut BTreeSet<String>) -> String {
    let preferred_raw = match label {
        "src" | "lib" => "core",
        "." => "root",
        other if other.ends_with("/src") => other,
        other => other.rsplit('/').next().unwrap_or(other),
    };
    let primary = sanitize_entity_id(preferred_raw);
    if used.insert(primary.clone()) {
        return primary;
    }
    let full = sanitize_entity_id(label);
    if full != primary && used.insert(full.clone()) {
        return full;
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{primary}_{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

fn sanitize_entity_id(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_underscore = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
        }
    }
    let trimmed = out.trim_matches('_');
    let mut id = if trimmed.is_empty() {
        "c_mod".to_string()
    } else if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("c_{trimmed}")
    } else {
        trimmed.to_string()
    };
    if KCL_RESERVED_KEYWORDS.contains(&id.as_str()) {
        id.push_str("_cmp");
    }
    id
}

fn escape_kcl_str(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ael_model::{EntityKey, EntityKind};
    use ael_testkit::TestRepo;

    #[test]
    fn init_from_scan_binds_a_colocated_public_operation_and_its_test() {
        let repo = TestRepo::non_git();
        repo.write(
            "src/middleware/guard/index.ts",
            "export function guard() {}",
        )
        .write(
            "src/middleware/guard/index.test.ts",
            "it('guards requests', () => {});",
        );
        init_workspace_from_scan(repo.root(), Some("operations"), &[], &[]).unwrap();

        let config = crate::EngineConfig::new(repo.root());
        let options = crate::CheckOptions {
            strict: true,
            ..Default::default()
        };
        let mut engine = crate::Engine::new(config.clone()).unwrap();
        let report = engine.check(&options).unwrap();
        assert!(
            report
                .diagnostics()
                .iter()
                .all(|d| d.rule == ael_model::Rule::DriftNeedsLock),
            "before `ael lock` the scaffold fails strict on needs-lock only: {:?}",
            report.diagnostics()
        );
        assert!(!report.passed());
        engine.lock().unwrap();
        let report = engine.check(&options).unwrap();
        assert!(
            report.diagnostics().is_empty(),
            "{:?}",
            report.diagnostics()
        );

        repo.write(
            "src/middleware/guard/index.ts",
            "export function guard(enabled: boolean) {}",
        );
        fs::remove_file(repo.path("src/middleware/guard/index.test.ts")).unwrap();
        let report = crate::Engine::new(config).unwrap().check(&options).unwrap();
        for rule in [
            ael_model::Rule::BindMissingVerifier,
            ael_model::Rule::DriftSignatureChanged,
        ] {
            assert!(
                report.diagnostics().iter().any(|d| d.rule == rule),
                "{:?}",
                report.diagnostics()
            );
        }
    }

    #[test]
    fn init_from_scan_enforces_one_way_edges_without_forbidding_mutual_imports() {
        let repo = TestRepo::non_git();
        repo.write(
            "src/api/a.ts",
            "import { base } from '../base/main'; export const api = 1;",
        )
        .write("src/api/b.ts", "import { base } from '../base/main';")
        .write("src/base/main.ts", "export const base = 1;")
        .write("src/left/main.ts", "import '../right/main';")
        .write("src/right/main.ts", "import '../left/main';");
        init_workspace_from_scan(repo.root(), Some("boundaries"), &[], &[]).unwrap();

        let workspace = ael_kcl::load_workspace(repo.root()).unwrap();
        let base = EntityKey::new(EntityKind::Component, "base");
        let api = EntityKey::new(EntityKind::Component, "api");
        let left = EntityKey::new(EntityKind::Component, "left");
        let right = EntityKey::new(EntityKind::Component, "right");
        let forbids = workspace.graph.forbidden_components();
        assert!(forbids[&base].contains(&api));
        assert!(!forbids[&left].contains(&right) && !forbids[&right].contains(&left));

        let config = crate::EngineConfig::new(repo.root());
        let options = crate::CheckOptions {
            strict: true,
            ..Default::default()
        };
        let report = crate::Engine::new(config.clone())
            .unwrap()
            .check(&options)
            .unwrap();
        assert!(report.passed(), "{:?}", report.diagnostics());
        assert!(
            report.diagnostics().is_empty(),
            "{:?}",
            report.diagnostics()
        );

        repo.write(
            "src/base/main.ts",
            "import { api } from '../api/a'; export const base = 1;",
        );
        let report = crate::Engine::new(config).unwrap().check(&options).unwrap();
        assert!(
            report
                .diagnostics()
                .iter()
                .any(|d| d.rule == ael_model::Rule::ArchForbiddenDep)
        );
    }

    #[test]
    fn init_from_scan_ignores_fixtures_and_scaffolds_rust_entrypoint() {
        let repo = TestRepo::non_git();
        repo.write("fixtures/sample.rs", "pub fn fixture_helper() {}\n")
            .write("src/lib.rs", "pub mod broker;\n")
            .write(
                "src/broker/mod.rs",
                "pub struct Broker;\nimpl Broker { pub fn start(&self) {} }\n",
            );

        let report = init_workspace_from_scan(repo.root(), Some("demo"), &[], &[]).unwrap();
        assert!(report.created_files.iter().any(|p| p.ends_with("system.k")));

        let manifest = fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap();
        assert!(
            manifest.contains("[ael]"),
            "expected [ael] section in kcl.mod:\n{manifest}"
        );
        let ignores = ael_kcl::load_ignore_patterns(&repo.path(".ael")).unwrap();
        assert_eq!(ignores, vec!["fixtures/**".to_owned()]);

        let system_k = fs::read_to_string(repo.path(".ael/system.k")).unwrap();
        assert!(system_k.contains("ael check && ael map"), "{system_k}");
        assert!(system_k.contains("ael.Component(\"broker\")"), "{system_k}");
        assert!(
            !system_k.contains("ael.Component(\"fixtures\")"),
            "should not scaffold dummy fixtures component:\n{system_k}"
        );

        let ws = ael_kcl::load_workspace(repo.root()).unwrap();
        assert!(
            !ws.graph.has_errors(),
            "scaffolded workspace should compile cleanly: {:?}",
            ws.graph.diagnostics
        );
        let components: Vec<&EntityKey> = ws
            .graph
            .entities
            .keys()
            .filter(|k| k.kind == EntityKind::Component)
            .collect();
        assert_eq!(
            components,
            vec![
                &EntityKey::new(EntityKind::Component, "broker"),
                &EntityKey::new(EntityKind::Component, "core"),
            ]
        );
        assert_eq!(
            ws.graph
                .owned_globs(&EntityKey::new(EntityKind::Component, "core")),
            ["src/*"]
        );
    }

    #[test]
    fn init_from_scan_keeps_barrel_when_only_file_and_merges_extra_ignores() {
        let barrel_only = TestRepo::non_git();
        barrel_only.write("src/lib.rs", "pub mod missing;\n");
        init_workspace_from_scan(
            barrel_only.root(),
            Some("barrel_only"),
            &[],
            &["custom_gen/**".to_owned()],
        )
        .unwrap();
        let ignores = ael_kcl::load_ignore_patterns(&barrel_only.path(".ael")).unwrap();
        assert_eq!(ignores, vec!["custom_gen/**".to_owned()]);
        let system_k = fs::read_to_string(barrel_only.path(".ael/system.k")).unwrap();
        assert!(system_k.contains("ael.Component(\"core\")"), "{system_k}");
    }

    #[test]
    fn init_from_scan_auto_ignores_vendored_deps_and_third_party() {
        let repo = TestRepo::non_git();
        repo.write("src/server.c", "int main(void) { return 0; }\n");
        repo.write("deps/lua/lua.c", "int lua_open(void) { return 1; }\n");
        repo.write(
            "third_party/zlib/zlib.c",
            "int compress_buf(void) { return 2; }\n",
        );

        init_workspace_from_scan(repo.root(), Some("c_app"), &[], &[]).unwrap();
        let ignores = ael_kcl::load_ignore_patterns(&repo.path(".ael")).unwrap();
        assert!(ignores.contains(&"deps/**".to_owned()), "{ignores:?}");
        assert!(
            ignores.contains(&"third_party/**".to_owned()),
            "{ignores:?}"
        );

        let system_k = fs::read_to_string(repo.path(".ael/system.k")).unwrap();
        assert!(
            !system_k.contains("ael.Component(\"deps\")")
                && !system_k.contains("ael.Component(\"third_party\")"),
            "vendored directories should not be scaffolded as components:\n{system_k}"
        );
    }
}
