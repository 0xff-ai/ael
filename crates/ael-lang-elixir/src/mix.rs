//! Mix (`mix.exs`) project model parsed via Tree-sitter.

use std::collections::{BTreeMap, BTreeSet};

use ael_ast::RepoPath;
use ael_ast::core::{
    CoreBuildUnit, ModelLoad, NameCandidate, ProjectModel, ProjectModelId, UnitInclusion,
};
use ael_ast::project_model::{ManifestFiles, ManifestPattern, manifest_parts};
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

    fn build_unit_kind(&self) -> &'static str {
        "mix"
    }

    fn manifests(&self) -> &'static [ManifestPattern] {
        &[ManifestPattern::Exact("mix.exs")]
    }

    fn load(&self, files: &ManifestFiles) -> ModelLoad<Self::Loaded> {
        ModelLoad::load(files, |data: &mut MixData, _issues, path, source| {
            let (dir, _) = manifest_parts(path.as_str());
            data.projects
                .insert(dir.to_owned(), parse_mix_exs(source?)?);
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
    let mut attrs = BTreeMap::new();
    let mut manifest = MixManifest::default();
    root.walk_preorder(|node| {
        if node.kind() == "unary_operator"
            && node.field_str("operator", source) == Some("@")
            && let Some(op) = node.child_by_field_name("operand")
            && op.kind() == "call"
            && let Some(attr) = op.field_str("target", source)
            && let Some(first) = op
                .named_child_iter()
                .find(|n| n.kind() == "arguments")
                .and_then(NodeExt::first_named)
            && let Some(val) = atom_or_attr(first, source, &attrs)
        {
            attrs.insert(attr.to_owned(), val);
            return false;
        }
        if node.kind() != "call"
            || !matches!(node.field_str("target", source), Some("def" | "defp"))
        {
            return true;
        }
        match def_head_name(node, source) {
            Some("project") => {
                if let Some(body) = do_body(node) {
                    body.walk_preorder(|n| {
                        if manifest.app.is_some() {
                            return false;
                        }
                        if n.kind() == "pair"
                            && let (Some(key), Some(val)) =
                                (n.child_by_field_name("key"), n.child_by_field_name("value"))
                            && key.text(source).trim().trim_end_matches(':') == "app"
                            && let Some(app) = atom_or_attr(val, source, &attrs)
                        {
                            manifest.app = Some(app);
                            return false;
                        }
                        true
                    });
                }
                false
            }
            Some("deps") => {
                if let Some(body) = do_body(node) {
                    body.walk_preorder(|n| {
                        if n.kind() == "tuple"
                            && let Some(dep) =
                                n.first_named().and_then(|first| atom_name(first, source))
                        {
                            manifest.deps.insert(dep.to_owned());
                            return false;
                        }
                        true
                    });
                }
                false
            }
            _ => true,
        }
    });
    Ok(manifest)
}

fn def_head_name<'a>(call: Node<'a>, source: &'a str) -> Option<&'a str> {
    let head = call
        .named_child_iter()
        .find(|n| n.kind() == "arguments")?
        .first_named()?;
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
    call.named_child_iter()
        .find(|n| n.kind() == "arguments")?
        .named_child_iter()
        .find(|n| n.kind() == "keywords")?
        .named_child_iter()
        .find_map(|pair| {
            let key = pair.child_by_field_name("key")?;
            (key.kind() == "keyword").then_some(pair.child_by_field_name("value")?)
        })
}

fn atom_name<'a>(node: Node<'a>, source: &'a str) -> Option<&'a str> {
    (node.kind() == "atom")
        .then(|| node.text(source).strip_prefix(':'))
        .flatten()
        .filter(|name| !name.is_empty())
}

fn atom_or_attr(node: Node<'_>, source: &str, attrs: &BTreeMap<String, String>) -> Option<String> {
    if let Some(atom) = atom_name(node, source) {
        return Some(atom.to_owned());
    }
    (node.kind() == "unary_operator")
        .then(|| node.text(source).trim().strip_prefix('@'))
        .flatten()
        .and_then(|attr| attrs.get(attr.trim()).cloned())
}
