//! Evaluate only explicitly selected proposals and their prerequisites.
use ael_model::{
    Entity, EntityKey, GlobRef, Graph, GraphDiff, ImplBinding, SecurityBinding, Workspace,
};
use anyhow::{Context, Result, bail, ensure};
use fs_err as fs;
use kcl_ast::ast::Stmt;
use kcl_parser::{ParseSession, load_program, parse_file_with_global_session};
use kcl_runner::{ExecProgramArgs, execute};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::layout::reject_if_symlink;

/// A speculative workspace and the semantic delta from the current checkout.
pub struct Projection {
    pub workspace: Workspace,
    pub diff: GraphDiff,
    pub selected: Vec<String>,
}

#[derive(Deserialize)]
struct Proposal {
    id: String,
    document: String,
    affects: Vec<EntityKey>,
    depends_on: Vec<String>,
    supersedes: Vec<String>,
}

#[derive(Deserialize)]
struct Bundle {
    proposals: Vec<Proposal>,
    additions: Vec<Map<String, Value>>,
    patches: Vec<Patch>,
    removals: Vec<EntityKey>,
}

#[derive(Deserialize)]
struct Patch {
    key: EntityKey,
    #[serde(flatten)]
    fields: Map<String, Value>,
}

const COLLECTOR: &str = r"import packs.rfc
import overlay
bundle = {
    proposals = rfc.Proposal.instances(True)
    additions = [item.entity for item in overlay.Add.instances(True)]
    patches = overlay.Patch.instances(True)
    removals = [item.key for item in overlay.Remove.instances(True)]
}
";

fn evaluate(dir: &Path) -> Result<Bundle> {
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    fs::create_dir_all(root.join("packs/rfc"))?;
    fs::create_dir(root.join("overlay"))?;
    fs::write(
        root.join("packs/rfc/main.k"),
        include_str!("../../../schema/projection/packs/rfc/proposal.k"),
    )?;
    fs::write(
        root.join("overlay/main.k"),
        include_str!("../../../schema/projection/overlay/main.k"),
    )?;
    crate::codegen::materialize_ontology(&root.join("ael"))?;
    fs::write(
        root.join("kcl.mod"),
        "[package]\nname = \"projection\"\nversion = \"0.1.0\"\n",
    )?;
    fs::write(root.join("zz_collect.k"), COLLECTOR)?;
    #[expect(
        clippy::arc_with_non_send_sync,
        reason = "KCL requires ParseSessionRef"
    )]
    let session = Arc::new(ParseSession::default());
    for name in ["rfc.k", "overlay.k"] {
        let path = dir.join(name);
        if name == "overlay.k" && !path.try_exists()? {
            continue;
        }
        reject_if_symlink(&path)?;
        let file = root.join(name);
        fs::copy(path, &file)?;
        let module =
            parse_file_with_global_session(session.clone(), &file.to_string_lossy(), None)?;
        for stmt in module.body {
            if let Stmt::Import(import) = stmt.node {
                ensure!(
                    matches!(
                        import.path.node.as_str(),
                        "ael" | "ael.ref" | "packs.rfc" | "overlay"
                    ),
                    "unsupported proposal import {}",
                    import.path.node
                );
            }
        }
    }
    let args = ExecProgramArgs {
        work_dir: Some(root.display().to_string()),
        k_filename_list: ["rfc.k", "overlay.k", "zz_collect.k"]
            .iter()
            .map(|name| root.join(name))
            .filter(|p| p.exists())
            .map(|p| p.display().to_string())
            .collect(),
        path_selector: vec!["bundle".into()],
        disable_yaml_result: true,
        format: Some("json".into()),
        ..Default::default()
    };
    let mut opts = args.get_load_program_options();
    opts.vendor_dirs.clear();
    let loaded = load_program(session.clone(), &args.get_files(), Some(opts), None)?;
    let result = execute(session, loaded.program, &args)?;
    ensure!(result.err_message.is_empty(), "{}", result.err_message);
    let json: Value = serde_json::from_str(&result.json_result)?;
    Ok(serde_json::from_value(
        json.get("bundle").unwrap_or(&json).clone(),
    )?)
}

#[derive(Default)]
struct Selection {
    dirs: BTreeMap<String, PathBuf>,
    visiting: BTreeSet<String>,
    order: Vec<String>,
    bundles: BTreeMap<String, Bundle>,
}

impl Selection {
    fn visit(&mut self, number: &str) -> Result<()> {
        if self.bundles.contains_key(number) {
            return Ok(());
        }
        ensure!(
            self.visiting.insert(number.into()),
            "RFC dependency cycle at {number}"
        );
        let dir = self
            .dirs
            .get(number)
            .with_context(|| format!("unknown RFC {number}"))?;
        reject_if_symlink(dir)?;
        let bundle = evaluate(dir).with_context(|| format!("reading RFC {number}"))?;
        let [proposal] = bundle.proposals.as_slice() else {
            bail!("RFC {number} requires exactly one Proposal")
        };
        let doc = dir.join(&proposal.document).canonicalize()?;
        ensure!(
            doc.starts_with(dir.canonicalize()?)
                && doc.is_file()
                && !fs::read_to_string(doc)?.trim().is_empty(),
            "invalid document for RFC {number}"
        );
        for other in &proposal.supersedes {
            ensure!(
                other != number && self.dirs.contains_key(other),
                "invalid supersedes {other} in RFC {number}"
            );
        }
        for dep in &proposal.depends_on {
            self.visit(dep)?;
        }
        self.visiting.remove(number);
        self.order.push(number.into());
        self.bundles.insert(number.into(), bundle);
        Ok(())
    }
}

/// Project four-digit RFC numbers onto the live graph without editing authored files.
///
/// # Errors
/// Invalid inputs, dependency cycles and competing edits abort the projection.
/// Inspect the returned graph diagnostics for structural violations.
pub fn project(root: &Path, numbers: &[String]) -> Result<Projection> {
    let root = root.to_owned();
    let numbers = numbers.to_vec();
    crate::timeout::run(crate::timeout::default_timeout(), move || {
        let mut workspace = crate::cache::load(&root.join(".ael"))?;
        if let Some(error) = workspace.compile_error_summary() {
            bail!("{error}")
        }
        let mut selection = Selection::default();
        let rfcs = root.join("rfcs");
        reject_if_symlink(&rfcs)?;
        for entry in fs::read_dir(rfcs)? {
            let path = entry?.path();
            let Some((number, _)) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|s| s.split_once('-'))
            else {
                continue;
            };
            if number.len() == 4 && number.bytes().all(|c| c.is_ascii_digit()) && path.is_dir() {
                ensure!(
                    selection
                        .dirs
                        .insert(number.to_owned(), path.clone())
                        .is_none(),
                    "duplicate RFC {number}"
                );
            }
        }
        for number in numbers.into_iter().collect::<BTreeSet<_>>() {
            selection.visit(&number)?;
        }
        ensure!(!selection.order.is_empty(), "select at least one RFC");
        let entities = selection.apply(&workspace.graph)?;
        let graph = rebuild(&workspace.graph, entities);
        let diff = workspace.graph.diff(&graph, &[]);
        workspace.graph = graph;
        Ok(Projection {
            workspace,
            diff,
            selected: selection.order,
        })
    })
}

impl Selection {
    fn apply(&self, base: &Graph) -> Result<Vec<Entity>> {
        let mut entities = base.entities.clone();
        let mut ids = BTreeSet::new();
        let mut writes = BTreeMap::new();
        let mut removed = BTreeMap::new();
        for number in &self.order {
            let bundle = &self.bundles[number];
            let proposal = &bundle.proposals[0];
            ensure!(
                ids.insert(&proposal.id),
                "duplicate proposal {}",
                proposal.id
            );
            for other in &proposal.supersedes {
                ensure!(
                    !self.bundles.contains_key(other),
                    "RFC {number} supersedes selected RFC {other}"
                );
            }
            for key in &proposal.affects {
                ensure!(
                    entities.contains_key(key),
                    "RFC {number} affects unknown {key}"
                );
            }
            for raw in &bundle.additions {
                let entity = Entity::from_raw_map(raw.clone())?;
                let key = entity.key.clone();
                ensure!(
                    !removed.contains_key(&key) && entities.insert(key.clone(), entity).is_none(),
                    "RFC {number} cannot add {key} twice or replace it"
                );
            }
            for patch in &bundle.patches {
                let key = &patch.key;
                let entity = entities
                    .get_mut(key)
                    .with_context(|| format!("RFC {number} cannot patch missing {key}"))?;
                let mut raw = entity.to_raw_map();
                ensure!(!patch.fields.is_empty(), "empty patch for {key}");
                for (field, value) in &patch.fields {
                    ensure!(
                        matches!(
                            field.as_str(),
                            "title" | "statement" | "description" | "rationale"
                        ) || key.kind.known_fields().contains(&field.as_str()),
                        "invalid patch field {key}.{field}"
                    );
                    if let Some(other) = writes.insert((key, field), number) {
                        bail!("RFCs {other} and {number} both edit {key}.{field}");
                    }
                    raw.insert(field.clone(), value.clone());
                }
                let mut updated = Entity::from_raw_map(raw)?;
                updated.loc.clone_from(&entity.loc);
                *entity = updated;
            }
            for key in &bundle.removals {
                ensure!(
                    base.entities.contains_key(key) && entities.remove(key).is_some(),
                    "RFC {number} cannot remove missing or newly added {key}"
                );
                if let Some((_, other)) = writes.iter().find(|((target, _), _)| *target == key) {
                    bail!("RFC {number} removes {key} edited by RFC {other}");
                }
                removed.insert(key, number);
            }
        }
        Ok(entities.into_values().collect())
    }
}

// Rebuild indexes and run static rules with the surviving entities' original bindings.
fn rebuild(base: &Graph, entities: Vec<Entity>) -> Graph {
    let mut implementation = Vec::new();
    let mut security = Vec::new();
    for entity in &entities {
        let key = &entity.key;
        if let Some(b) = base.impl_bindings.get(key) {
            implementation.push(ImplBinding {
                target: key.clone(),
                loc: None,
                packages: (!b.packages.is_empty()).then(|| b.packages.clone()),
                owns: b
                    .owns
                    .iter()
                    .map(|pattern| GlobRef {
                        pattern: pattern.clone(),
                        purpose: b.own_purposes.get(pattern).cloned(),
                    })
                    .collect(),
                code: b.code.clone(),
                verified_by: b.verified_by.clone(),
                unverified: b.unverified.clone(),
            });
        }
        if let Some(b) = base.security_bindings.get(key) {
            security.push(SecurityBinding {
                target: key.clone(),
                loc: None,
                privilege: b.privilege,
                integrity: b.integrity,
                confidentiality: b.confidentiality,
                sanitizes: b.sanitizes.clone(),
            });
        }
    }
    Graph::build_with_overlays(
        entities,
        implementation,
        security,
        base.enabled_packs.clone(),
        vec![],
    )
}
