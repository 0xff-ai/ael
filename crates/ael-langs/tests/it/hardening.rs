use crate::support::TestRepo;
use ael_ast::RepoFileKind::*;
use std::path::Path;

#[test]
fn malformed_manifests() {
    for (file, body) in [
        ("pnpm-workspace.yaml", "packages: ["),
        ("foundry.toml", "[profile.default]\nlibs=5"),
        ("remappings.txt", "not a mapping"),
        ("Cargo.toml", "[workspace]\nexclude=['[']"),
        ("package.json", r#"{"workspaces":["*","!["]}"#),
    ] {
        let mut index = ael_langs::builtins().new_index();
        index.insert(file, body);
        assert!(index.manifest_issues().any(|i| i.path == file), "{file}");
    }
}

#[test]
fn duplicate_package() {
    let mut index = index_with!["pnpm-workspace.yaml" => "packages: ['packages/*']"];
    for dir in ["a", "b"] {
        index.insert(
            &format!("packages/{dir}/package.json"),
            r#"{"name":"shared","main":"index.ts"}"#,
        );
        index.insert(&format!("packages/{dir}/index.ts"), "export const x=1;");
    }
    index.insert("app.ts", "import 'shared';");
    let span = index.file_imports("app.ts").next().unwrap();
    assert!(index.resolve_import_targets(span).is_empty());
    assert!(
        matches!(index.resolve_import_outcome(span).issues.as_slice(),
        [ael_ast::resolve::ResolutionIssue::Ambiguous {candidates}]
        if candidates == &["packages/a", "packages/b"])
    );
}

#[test]
fn repository_paths_are_lossless() {
    for path in [
        "", "/root", "a//b", "a/.", "../a", "a/../b", "x/", "C:file", "a/C:file", "x\0", "a\\b",
    ] {
        assert!(ael_ast::RepoPath::parse(path).is_err(), "{path:?}");
    }
    assert_eq!(ael_ast::RepoPath::parse("src/λ.rs").unwrap(), "src/λ.rs");
}

#[test]
fn cfg_literals_are_opaque() {
    let src = r##"#[cfg(all(not(target_os = r"\"), not(target_os = "),test,(")))]
pub fn leak(){crate::hidden::run();}
#[cfg(any(test,all(test,feature="a")))]
pub fn gated(){crate::gated::run();}
#[app::test] fn helper(){call!(hidden /* a */ :: run());}"##;
    let spans = ael_langs::builtins().extract_symbols(Path::new("lib.rs"), src);
    assert!(spans.iter().any(|s| s.name == "leak" && s.is_public()));
    assert!(!spans.iter().any(|s| s.name == "crate::gated::run"));
    assert!(spans.iter().any(|s| s.name == "hidden::run"));
}

#[test]
fn stale_import_probes_expire() {
    use ael_ast::{DirSource, ProbeStatus};
    let repo = crate::support::TestRepo::non_git();
    repo.write("app.ts", "import './gone';");
    let mut index = ael_langs::builtins().build_index(repo.root(), &[]);
    index.remove_file("app.ts");
    index.refresh_probes(&DirSource::new(repo.root()));
    assert_eq!(index.probe("gone.ts"), ProbeStatus::Unavailable);
    index.insert("gone.ts", "export const x=1;");
    assert_eq!(index.probe("gone.ts"), ProbeStatus::Enumerated);
}

#[test]
fn cargo_membership_follows_local_paths_but_not_unrelated_packages() {
    let index = index_with![
        "Cargo.toml" => "[workspace]\n[package]\nname='app'\n[dependencies]\nlib={path='lib'}",
        "lib/Cargo.toml" => "[package]\nname='lib'",
        "tool/Cargo.toml" => "[package]\nname='tool'",
        "other/Cargo.toml" => "[package]\nname='other'\nversion.workspace=true",
    ];
    let names: Vec<_> = index
        .build_units()
        .into_iter()
        .filter_map(|u| u.name)
        .collect();
    assert_eq!(names, ["app", "lib"]);
    assert!(
        index
            .manifest_issues()
            .any(|i| i.path == "other/Cargo.toml")
    );
}

#[test]
fn rooted_manifest_cannot_replace_the_repository_manifest() {
    let index = index_with![
        "Cargo.toml" => "[package]\nname='root'",
        "/Cargo.toml" => "[package]\nname='alias'",
    ];
    assert_eq!(index.build_units()[0].name.as_deref(), Some("root"));
    assert!(
        index
            .manifest_issues()
            .any(|issue| issue.path == "/Cargo.toml")
    );
}

#[test]
fn config_chain_in_one_batch() {
    let mut index = ael_langs::builtins().new_index();
    let updates = [
        (
            "config/base.json",
            r#"{"compilerOptions":{"baseUrl":"..","paths":{"alias":["./impl.ts"]}}}"#,
        ),
        ("tsconfig.json", r#"{"extends":"./config/options"}"#),
        ("config/options.json", r#"{"extends":"./base.json"}"#),
        ("app.ts", "import 'alias';"),
        ("impl.ts", "export const x=1;"),
    ]
    .map(|(path, src)| ael_ast::FileUpdate {
        path: path.into(),
        bytes: src.as_bytes().into(),
        mode: ael_ast::FileUpdateMode::InsertProduction,
    });
    index.apply_batch(&updates);
    let span = index.file_imports("app.ts").next().unwrap();
    assert_eq!(index.resolve_import_targets(span), ["impl.ts"]);
}

#[test]
fn repository_scope_and_classification() {
    let repo = TestRepo::non_git();
    repo.write("spec/Foo.lean", "")
        .write("src/lib.rs", "")
        .write("vendor/dep.rs", "");
    let files = ael_langs::builtins().repo_files(repo.root());
    assert!(files.contains("spec/Foo.lean") && files.contains("src/lib.rs"));
    assert!(!files.contains("vendor/dep.rs"));
    let lang = |id| ael_langs::builtins().language_id(id).unwrap();
    assert_eq!(
        ael_langs::builtins().classify_repo_path("pkg/widget.spec.ts"),
        Test(lang("typescript"))
    );
    assert_eq!(
        ael_langs::builtins().classify_repo_path("cmd/main.go"),
        Source(lang("go"))
    );
    assert_eq!(
        ael_langs::builtins().classify_repo_path("spec/Foo.lean"),
        Other
    );
    assert_eq!(
        ael_langs::builtins().classify_repo_path("ci/build.yml"),
        Other
    );
    assert_eq!(ael_langs::builtins().language_id("ts"), None);
}
