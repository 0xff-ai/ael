//! Mix (`mix.exs`) project model parsed directly via Tree-sitter.

use std::collections::{BTreeMap, BTreeSet};

use ael_ast::RepoPath;
use ael_ast::core::{
    CoreBuildUnit, ModelLoad, NameCandidate, ProjectModel, ProjectModelId, UnitInclusion,
};
use ael_ast::project_model::{LoadInput, ManifestPattern, manifest_parts};
use ael_ast::query::{NodeExt, parse_tree};
use tree_sitter::Node;

pub const MIX_MODEL_ID: ProjectModelId = ProjectModelId::new("mix");

#[derive(Clone, Default)]
pub struct MixModel;

#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct MixManifest {
    pub app: Option<String>,
    pub deps: BTreeSet<String>,
}

#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct MixData {
    pub projects: BTreeMap<String, MixManifest>,
}

impl ProjectModel for MixModel {
    type Loaded = MixData;
    type FileCache = ();

    fn id(&self) -> ProjectModelId {
        MIX_MODEL_ID
    }

    fn manifests(&self) -> &'static [ManifestPattern] {
        &[ManifestPattern::Exact("mix.exs")]
    }

    fn load(&self, input: &LoadInput<'_>) -> ModelLoad<Self::Loaded> {
        ModelLoad::load(input, |data: &mut MixData, _issues, path, source| {
            let (dir, _) = manifest_parts(path.as_str());
            let manifest = parse_mix_exs(source?)?;
            data.projects.insert(dir.to_owned(), manifest);
            Ok(())
        })
    }

    fn build_units(&self, loaded: &ModelLoad<Self::Loaded>) -> Vec<CoreBuildUnit> {
        loaded
            .data
            .projects
            .iter()
            .map(|(dir, manifest)| CoreBuildUnit {
                root: RepoPath::new(dir),
                kind: self.build_unit_kind(),
                name: manifest.app.clone(),
                exports: Vec::new(),
                complete: !loaded.has_issue_in_dir(dir),
                inclusion: UnitInclusion::for_root(dir),
            })
            .collect()
    }

    fn project_name(&self, loaded: &ModelLoad<Self::Loaded>) -> Option<NameCandidate> {
        Some(NameCandidate {
            priority: 50,
            name: loaded.data.projects.get("")?.app.clone()?,
        })
    }
}

fn parse_mix_exs(source: &str) -> Result<MixManifest, String> {
    let lang = tree_sitter_elixir::LANGUAGE.into();
    let tree = parse_tree(&lang, source).ok_or_else(|| "failed to parse mix.exs".to_owned())?;
    let root = tree.root_node();
    if root.has_error() {
        return Err("syntax error in mix.exs".to_owned());
    }
    let mut manifest = MixManifest::default();
    root.walk_preorder(|node| {
        if node.kind() != "call" {
            return true;
        }
        let Some(kw) = node.field_str("target", source) else {
            return true;
        };
        if !matches!(kw, "def" | "defp") {
            return true;
        }
        let Some(fn_name) = def_head_name(node, source) else {
            return true;
        };
        match fn_name {
            "project" => {
                if let Some(body) = do_body(node) {
                    collect_app_atom(body, source, &mut manifest.app);
                }
                false
            }
            "deps" => {
                if let Some(body) = do_body(node) {
                    collect_dep_atoms(body, source, &mut manifest.deps);
                }
                false
            }
            _ => true,
        }
    });
    Ok(manifest)
}

fn def_head_name<'a>(call: Node<'a>, source: &'a str) -> Option<&'a str> {
    let args = call.named_child_iter().find(|n| n.kind() == "arguments")?;
    let head = args.first_named()?;
    match head.kind() {
        "identifier" => Some(head.text(source)),
        "call" => head.field_str("target", source),
        _ => None,
    }
}

fn do_body(call: Node<'_>) -> Option<Node<'_>> {
    if let Some(block) = call.named_child_iter().find(|n| n.kind() == "do_block") {
        return Some(block);
    }
    let args = call.named_child_iter().find(|n| n.kind() == "arguments")?;
    args.named_child_iter()
        .find(|n| n.kind() == "keywords")
        .and_then(|kws| {
            kws.named_child_iter().find_map(|pair| {
                let key = pair.child_by_field_name("key")?;
                (key.kind() == "keyword").then_some(pair.child_by_field_name("value")?)
            })
        })
}

fn atom_name<'a>(node: Node<'a>, source: &'a str) -> Option<&'a str> {
    match node.kind() {
        "atom" => node.text(source).strip_prefix(':'),
        _ => None,
    }
}

fn collect_app_atom(body: Node<'_>, source: &str, out: &mut Option<String>) {
    body.walk_preorder(|node| {
        if out.is_some() {
            return false;
        }
        if node.kind() == "pair"
            && let (Some(key), Some(val)) = (
                node.child_by_field_name("key"),
                node.child_by_field_name("value"),
            )
            && key.text(source).trim().trim_end_matches(':') == "app"
            && let Some(app) = atom_name(val, source)
        {
            *out = Some(app.to_owned());
            return false;
        }
        true
    });
}

fn collect_dep_atoms(body: Node<'_>, source: &str, out: &mut BTreeSet<String>) {
    body.walk_preorder(|node| {
        if node.kind() == "tuple"
            && let Some(first) = node.first_named()
            && let Some(dep) = atom_name(first, source)
        {
            out.insert(dep.to_owned());
            return false;
        }
        true
    });
}
