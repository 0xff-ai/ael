//! Ownership globs are validated against the repository file universe, not only the parsed source
//! index. `contract` and the ownership check must agree about every file in that universe
//! (issue #28).

use std::collections::BTreeSet;

use ael_ast::{SymbolIndex, glob_matches};
use ael_engine::{BoundWorkspace, CheckOptions, Engine, EngineConfig, contract::EditContract};
use ael_model::Rule;
use ael_testkit::TestRepo;
use hegel::{Database, TestCase, generators as gs};
use serde_json::json;

use crate::{bind_owns, entity, graph};

/// Directories a generated repository places files under.
const DIRS: [&str; 5] = ["spec", "cmd", "kernels", "ci", "src"];
/// Extensions covering a parsed language, a language without an adapter, and plain assets.
const EXTS: [&str; 5] = [".go", ".rs", ".lean", ".cu", ".yml"];
const EXCLUDED_PREFIX: &str = "vendor";

/// How a generated file is placed relative to Git and AEL's scope rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placement {
    Tracked,
    Untracked,
    GitIgnored,
    ExcludedDirectory,
}

const PLACEMENTS: [Placement; 4] = [
    Placement::Tracked,
    Placement::Untracked,
    Placement::GitIgnored,
    Placement::ExcludedDirectory,
];

#[derive(Debug, Clone)]
struct PlannedFile {
    path: String,
    placement: Placement,
}

/// Glob candidates for ownership bindings: real directories, misspelled ones, a file-extension
/// glob, and a directory that never exists.
fn glob_candidates() -> Vec<String> {
    let mut globs = Vec::new();
    for dir in DIRS {
        globs.push(format!("{dir}/**"));
        globs.push(format!("{dir}x/**"));
        globs.push(format!("{dir}/*.lean"));
    }
    globs.push("missing/**".to_owned());
    globs
}

fn draw_index(tc: &TestCase, len: usize) -> usize {
    tc.draw(gs::integers::<usize>().max_value(len - 1))
}

fn plan_files(tc: &TestCase) -> Vec<PlannedFile> {
    let count = tc.draw(gs::integers::<usize>().max_value(12));
    let mut seen = BTreeSet::new();
    let mut files = Vec::new();
    for index in 0..count {
        let dir = DIRS[draw_index(tc, DIRS.len())];
        let ext = EXTS[draw_index(tc, EXTS.len())];
        let placement = PLACEMENTS[draw_index(tc, PLACEMENTS.len())];
        let path = match placement {
            Placement::ExcludedDirectory => format!("{EXCLUDED_PREFIX}/{dir}/f{index}{ext}"),
            _ => format!("{dir}/f{index}{ext}"),
        };
        if seen.insert(path.clone()) {
            files.push(PlannedFile { path, placement });
        }
    }
    files
}

/// Ownership-check result and contract result for one generated repository.
struct Expected {
    /// Repository files a generator placed in the universe: tracked or untracked, outside excluded
    /// directories, and not ignored by Git.
    universe: Vec<String>,
}

/// A parsed Go file outside the generated directories: it keeps the source gate open, so every
/// generated glob is validated against the repository.
const ANCHOR_SOURCE: &str = "app/main.go";

fn materialize(repo: &mut TestRepo, files: &[PlannedFile]) -> Expected {
    let gitignored: Vec<&str> = files
        .iter()
        .filter(|file| file.placement == Placement::GitIgnored)
        .map(|file| file.path.as_str())
        .collect();
    let mut gitignore = String::new();
    for path in &gitignored {
        gitignore.push_str(path);
        gitignore.push('\n');
    }
    repo.write(".gitignore", &gitignore);
    repo.write(ANCHOR_SOURCE, "package main\n\nfunc main() {}\n");
    for file in files {
        if file.placement == Placement::Tracked {
            repo.write(&file.path, "def placeholder := 0\n");
        }
    }
    repo.commit("generated tracked files");

    let mut universe = vec![".gitignore".to_owned(), ANCHOR_SOURCE.to_owned()];
    for file in files {
        match file.placement {
            Placement::Tracked => universe.push(file.path.clone()),
            Placement::Untracked => {
                repo.write(&file.path, "def placeholder := 0\n");
                universe.push(file.path.clone());
            }
            Placement::GitIgnored => {
                repo.write(&file.path, "def placeholder := 0\n");
            }
            Placement::ExcludedDirectory => {
                repo.write(&file.path, "def placeholder := 0\n");
            }
        }
    }
    universe.sort();
    universe.dedup();
    Expected { universe }
}

/// True when `glob` matches no file the generator placed in the universe.
fn expected_broken(glob: &str, universe: &[String]) -> bool {
    !universe.iter().any(|file| glob_matches(glob, file))
}

fn component_id(index: usize) -> String {
    format!("c{index}")
}

fn component_key(index: usize) -> String {
    format!("component.{}", component_id(index))
}

#[hegel::test(database = Database::Disabled, test_cases = 40)]
fn ownership_check_and_contract_agree_on_every_repository_file(tc: TestCase) {
    let files = plan_files(&tc);
    let candidates = glob_candidates();
    let component_count = 1 + draw_index(&tc, 3);
    let globs: Vec<String> = (0..component_count)
        .map(|_| candidates[draw_index(&tc, candidates.len())].clone())
        .collect();

    let mut repo = TestRepo::new();
    let expected = materialize(&mut repo, &files);

    let entities: Vec<_> = (0..component_count)
        .map(|index| {
            entity(json!({
                "kind": "component",
                "id": component_id(index),
                "statement": "Generated component.",
            }))
        })
        .collect();
    let binds: Vec<_> = globs
        .iter()
        .enumerate()
        .map(|(index, glob)| bind_owns(&component_id(index), &[glob.as_str()]))
        .collect();
    let graph = graph(entities, binds);
    let index = SymbolIndex::build(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &graph, &index);

    // Ownership check: a glob is broken exactly when the generator placed no universe file under it.
    let diagnostics = bound.verify_anchors();
    for (position, glob) in globs.iter().enumerate() {
        let component = component_key(position);
        let reported = diagnostics.iter().any(|diag| {
            diag.rule == Rule::BindBrokenAnchor
                && diag
                    .entity
                    .as_ref()
                    .is_some_and(|key| key.to_string() == component)
        });
        assert_eq!(
            reported,
            expected_broken(glob, &expected.universe),
            "broken-anchor for `{glob}` must agree with the universe model"
        );
    }

    // Contract: every universe file reports the same owners as the ownership check, and a glob
    // that the ownership check accepts is the owning glob that `contract` reports for some file.
    let mut owned_via = BTreeSet::new();
    for file in &expected.universe {
        let contract = EditContract::for_path(&bound, None, file)
            .unwrap_or_else(|err| panic!("contract for universe file `{file}` failed: {err:?}"));
        let contract_owners: BTreeSet<String> = contract
            .owners
            .iter()
            .map(|owner| owner.entity.clone())
            .collect();
        let check_owners: BTreeSet<String> = bound
            .file_components(file)
            .into_iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            contract_owners, check_owners,
            "contract and ownership check disagree about `{file}`"
        );
        for owner in &contract.owners {
            owned_via.insert((owner.entity.clone(), owner.glob.clone()));
        }
    }
    for (position, glob) in globs.iter().enumerate() {
        let found = owned_via.contains(&(component_key(position), glob.clone()));
        assert_eq!(
            found,
            !expected_broken(glob, &expected.universe),
            "contract owner for `{glob}` must match the ownership check"
        );
    }
}

const LEAN_ONLY_SPEC: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("spec_core") {
    title = "Formal specification core"
    statement = "The specification core defines the contracts that guide changes to the runtime."
}
impl.Bind(ref.component("spec_core")) { owns = [impl.glob("spec/**")] }
"#;

#[test]
fn warm_engine_revalidates_globs_when_a_lean_file_appears() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", LEAN_ONLY_SPEC);
    repo.write("cmd/main.go", "package main\n\nfunc main() {}\n");
    repo.commit("spec without a Lean file");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    let before = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        before
            .diagnostics()
            .iter()
            .any(|diag| diag.rule == Rule::BindBrokenAnchor),
        "a glob that matches no repository file is reported while the directory is absent"
    );

    repo.write("spec/Foo.lean", "def foo := 1\n");
    let after = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        after
            .diagnostics()
            .iter()
            .all(|diag| diag.rule != Rule::BindBrokenAnchor),
        "a warm engine must see the new Lean file without restarting"
    );
}
