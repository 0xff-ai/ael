//! Ownership globs are validated against the repository file universe, not only the parsed source
//! index. `contract` and the ownership check must agree about every file in that universe (#28).

use std::collections::BTreeSet;

use ael_ast::glob_matches;
use ael_engine::{BoundWorkspace, CheckOptions, ContractWorkspace, Engine, EngineConfig};
use ael_model::Rule;
use ael_testkit::TestRepo;
use hegel::{Database, TestCase, generators as gs};
use serde_json::json;

use crate::{bind_code, entity, graph};

const DIRS: [&str; 5] = ["spec", "cmd", "kernels", "ci", "src"];
const EXTS: [&str; 5] = [".go", ".rs", ".lean", ".cu", ".yml"];
const ANCHOR_SOURCE: &str = "app/main.go";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placement {
    Tracked,
    Untracked,
    GitIgnored,
    ExcludedDirectory,
}

fn plan_files(tc: &TestCase) -> Vec<(String, Placement)> {
    const PLACEMENTS: [Placement; 4] = [
        Placement::Tracked,
        Placement::Untracked,
        Placement::GitIgnored,
        Placement::ExcludedDirectory,
    ];
    let count = tc.draw(gs::integers::<usize>().max_value(12));
    let mut seen = BTreeSet::new();
    let mut files = Vec::new();
    for i in 0..count {
        let dir = DIRS[tc.draw(gs::integers::<usize>().max_value(DIRS.len() - 1))];
        let ext = EXTS[tc.draw(gs::integers::<usize>().max_value(EXTS.len() - 1))];
        let placement = PLACEMENTS[tc.draw(gs::integers::<usize>().max_value(3))];
        let path = match placement {
            Placement::ExcludedDirectory => format!("vendor/{dir}/f{i}{ext}"),
            _ => format!("{dir}/f{i}{ext}"),
        };
        if seen.insert(path.clone()) {
            files.push((path, placement));
        }
    }
    files
}

fn materialize(repo: &mut TestRepo, files: &[(String, Placement)]) -> Vec<String> {
    let gitignore: String = files
        .iter()
        .filter(|(_, p)| *p == Placement::GitIgnored)
        .map(|(path, _)| format!("{path}\n"))
        .collect();
    repo.write(".gitignore", &gitignore);
    repo.write(ANCHOR_SOURCE, "package main\n\nfunc main() {}\n");
    for (path, placement) in files {
        if *placement == Placement::Tracked {
            repo.write(path, "def placeholder := 0\n");
        }
    }
    repo.commit("generated tracked files");

    let mut universe = vec![".gitignore".to_owned(), ANCHOR_SOURCE.to_owned()];
    for (path, placement) in files {
        match placement {
            Placement::Tracked => universe.push(path.clone()),
            Placement::Untracked => {
                repo.write(path, "def placeholder := 0\n");
                universe.push(path.clone());
            }
            Placement::GitIgnored | Placement::ExcludedDirectory => {
                repo.write(path, "def placeholder := 0\n");
            }
        }
    }
    universe.sort();
    universe.dedup();
    universe
}

#[hegel::test(database = Database::Disabled, test_cases = 40)]
fn ownership_check_and_contract_agree_on_every_repository_file(tc: TestCase) {
    let files = plan_files(&tc);
    let candidates: Vec<String> = DIRS
        .iter()
        .flat_map(|d| [format!("{d}/**"), format!("{d}x/**"), format!("{d}/*.lean")])
        .chain(std::iter::once("missing/**".to_owned()))
        .collect();
    let component_count = 1 + tc.draw(gs::integers::<usize>().max_value(2));
    let globs: Vec<String> = (0..component_count)
        .map(|_| {
            candidates[tc.draw(gs::integers::<usize>().max_value(candidates.len() - 1))].clone()
        })
        .collect();

    let mut repo = TestRepo::new();
    let universe = materialize(&mut repo, &files);

    let entities = (0..component_count)
        .map(|i| {
            entity(json!({ "kind": "component", "id": format!("c{i}"), "statement": "Generated." }))
        })
        .collect();
    let binds = globs
        .iter()
        .enumerate()
        .map(|(i, glob)| bind_code(&format!("c{i}"), &[glob.as_str()]))
        .collect();
    let graph = graph(entities, binds);
    let index = ael_langs::builtins().build_index(repo.root(), &[]);
    let bound = BoundWorkspace::new(repo.root(), &graph, &index);

    let diagnostics = bound.verify_anchors();
    for (i, glob) in globs.iter().enumerate() {
        let key = format!("component.c{i}");
        let reported = diagnostics.iter().any(|d| {
            d.rule == Rule::BindBrokenAnchor
                && d.entity.as_ref().is_some_and(|e| e.to_string() == key)
        });
        assert_eq!(
            reported,
            !universe.iter().any(|f| glob_matches(glob, f)),
            "broken-anchor for `{glob}` must agree with universe"
        );
    }

    let mut owned_via = BTreeSet::new();
    for file in &universe {
        let contract = ContractWorkspace::for_path(&bound, None, file)
            .unwrap_or_else(|err| panic!("contract for `{file}` failed: {err:?}"));
        let contract_owners: BTreeSet<String> =
            contract.owners.iter().map(|o| o.entity.clone()).collect();
        let check_owners: BTreeSet<String> = bound
            .file_components(file)
            .into_iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            contract_owners, check_owners,
            "owners disagree for `{file}`"
        );
        for owner in &contract.owners {
            owned_via.insert((owner.entity.clone(), owner.glob.clone()));
        }
    }
    for (i, glob) in globs.iter().enumerate() {
        assert_eq!(
            owned_via.contains(&(format!("component.c{i}"), glob.clone())),
            universe.iter().any(|f| glob_matches(glob, f)),
            "contract owner for `{glob}` must match ownership check"
        );
    }
}

#[test]
fn warm_engine_revalidates_globs_when_a_lean_file_appears() {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[]).write_fixture(
        r#"
            //- .ael/system.k
            ael.Component("spec_core") {
                title = "Formal specification core"
                statement = "The specification core defines the contracts that guide changes to the runtime."
                binds = [impl.Bind {code = [impl.Glob("spec/**")]}]
            }
        "#,
    );
    repo.write("cmd/main.go", "package main\n\nfunc main() {}\n");
    repo.commit("spec without a Lean file");
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

    let before = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        before
            .diagnostics()
            .iter()
            .any(|d| d.rule == Rule::BindBrokenAnchor),
        "broken glob reported while spec/ is absent"
    );

    repo.write("spec/Foo.lean", "def foo := 1\n");
    let after = engine.check(&CheckOptions::default()).unwrap();
    assert!(
        after
            .diagnostics()
            .iter()
            .all(|d| d.rule != Rule::BindBrokenAnchor),
        "warm engine must see new Lean file without restarting"
    );
}
