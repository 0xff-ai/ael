use crate::{accepted_opts, open_engine, write_minimal_workspace};
use ael_ast::CoreFileView;
use ael_ast::{RepoPath, resolve::ProbeStatus::*};
use ael_engine::{DiffTarget::*, GitRepo, GitRev};
use ael_langs::LoweringCache;
use ael_model::{Rule::*, Severity::Warning};
use ael_testkit::{TestRepo, kcl};
use rstest::rstest;
use std::{fs, path::Path};

fn files(r: &TestRepo, paths: &str) {
    for p in paths.split_whitespace() {
        r.write(p, "");
    }
}
fn sources(root: &Path, expected: &str) {
    let list = GitRepo::new(root).repo_files().unwrap();
    let actual = list
        .paths()
        .filter(|p| ael_langs::builtins().supported_source(p));
    assert!(actual.eq(expected.split_whitespace()), "{list:?}");
}

#[test]
fn inventory() {
    let main = TestRepo::new();
    main.write(".gitignore", "i/\n*.gen.rs\n")
        .write(".git/info/exclude", "local.rs");
    files(&main, "u.rs i/x.rs");
    sources(main.root(), "u.rs");
    files(&main, "a/m.rs a/t.ts a2/n.rs b/o.rs vendor/s/f.rs d.rs");
    main.git(&["add", "-f", "."]);
    main.git(&["commit", "-m", "tracked"]);
    let r = TestRepo::non_git();
    main.git(&["worktree", "add", "--detach", r.root().to_str().unwrap()]);
    r.remove("d.rs").write("a/.gitignore", "sub/\n");
    let excluded = "local.rs i/z.rs vendor/b.rs .ael/kcl.mod";
    files(&r, excluded);
    files(&r, "new/g.rs target/t.rs .pi/extensions/ael.ts README.md");
    files(&r, "a/h.rs a/x.gen.rs a/sub/i.rs a/target/j.rs");
    let assets = "spec/Foo.lean kernels/k.cu ci/build.yml";
    files(&r, assets);
    let list = GitRepo::new(r.root()).repo_files().unwrap();
    assert!(assets.split_whitespace().all(|p| list.contains(p)));
    assert!(excluded.split_whitespace().all(|p| !list.contains(p)));
    assert!(list.any_match("spec/**") && !list.any_match("missing/**"));
    assert!(list.with_prefix("spec/").eq(["spec/Foo.lean"]));
    let expected = "a/h.rs a/m.rs a/t.ts a2/n.rs b/o.rs i/x.rs new/g.rs u.rs";
    sources(r.root(), expected);
    sources(&r.path("a"), "h.rs m.rs t.ts");
    sources(&r.path("vendor/s"), "f.rs");
}

#[cfg(unix)]
#[test]
fn links() -> anyhow::Result<()> {
    use std::os::unix::fs::symlink;
    let r = TestRepo::new();
    let out = TestRepo::non_git();
    files(&out, "secret.rs dir/mod.rs lib.rs");
    files(&r, "real.rs replaced.rs src/lib.rs");
    let link = |name: &str| symlink(out.path("secret.rs"), r.path(name));
    symlink("real.rs", r.path("in.rs"))?;
    link("out.rs")?;
    r.git(&["add", "."]);
    r.git(&["commit", "-m", "links"]);
    symlink("real.rs", r.path("new_in.rs"))?;
    link("new_out.rs")?;
    symlink(out.path("dir"), r.path("dir"))?;
    r.remove("replaced.rs").write("new.rs", "");
    link("replaced.rs")?;
    fs::remove_dir_all(r.path("src"))?;
    symlink(out.root(), r.path("src"))?;
    sources(r.root(), "new.rs real.rs");
    let git = GitRepo::new(r.root());
    assert!(!git.repo_files()?.contains("src/lib.rs"));
    assert!(git.working_tree_dirty_lines(&["src/lib.rs"]).is_empty());
    Ok(())
}

#[test]
fn revisions() -> anyhow::Result<()> {
    let mut r = TestRepo::new();
    r.write("lib.rs", "fn old(){}").write("t.rs", "fn v(){}");
    let oid = r.commit("old");
    r.annotated_tag("v1", "tag");
    fixture!(r,
        "lib.rs" => "fn new(){}", "\"a\"\nb.rs" => "fn odd(){}",
        "sub/m.rs" => "fn nested(){}",
        "app.ts" => "import './l'; import './d/m';",
    );
    r.write_bytes("bad.rs", b"\xff");
    r.git(&["add", "."]);
    r.git(&["update-index", "--chmod=+x", "lib.rs"]);
    let links = [("l.ts", "app.ts"), ("d", ".."), ("l.rs", "fn hidden(){}")];
    for (file, body) in links {
        r.write("body", body);
        let hash = String::from_utf8(r.git(&["hash-object", "-w", "body"]).stdout)?;
        let entry = format!("120000,{},{}", hash.trim(), file);
        r.git(&["update-index", "--add", "--cacheinfo", &entry]);
    }
    r.git(&["commit", "-m", "new"]);
    let cfg = ael_langs::builtins().config_from_ignore_patterns(&["t.rs".into()]);
    let rev = |p: &Path, name: &str| GitRepo::new(p).index_revision(&cfg, name);
    let root = r.root();
    for name in ["v1", "HEAD~1", &oid, &oid[..8]] {
        let i = rev(root, name)?;
        assert_eq!((i.resolve("old").count(), i.resolve("new").count()), (1, 0));
        assert!(!i.contains_file("t.rs"));
        assert_eq!(i.resolve_verification_target_in(None, "v").len(), 1);
    }
    let i = rev(root, "HEAD")?;
    let names = ["new", "odd", "hidden"];
    assert_eq!(names.map(|s| i.resolve(s).count()), [1, 1, 0]);
    assert!(i.contains_file("bad.rs") && !i.contains_file("l.rs"));
    for p in ["l.ts", "d/m.ts"] {
        assert!(i.probe(p) == Unavailable && !i.contains_file(p));
    }
    let sub = r.path("sub");
    let i = rev(&sub, "HEAD")?;
    assert!(i.contains_file("m.rs") && !i.contains_file("lib.rs"));
    assert_eq!(i.resolve("nested").count(), 1);
    assert!(!rev(&sub, "HEAD~1")?.has_source());
    assert!(rev(root, "missing").is_err() && rev(root, "   ").is_err());
    let err = rev(root, "--exec=evil").unwrap_err();
    assert!(err.to_string().contains("invalid Git revision"));
    let out = TestRepo::non_git();
    files(&out, "a.rs target/b.rs node_modules/c.ts notes.txt");
    sources(out.root(), "a.rs");
    assert!(rev(out.root(), "HEAD").is_err());
    r.git(&["clone", "--bare", ".", "bare.git"]);
    assert_eq!(rev(&r.path("bare.git"), "HEAD")?.resolve("new").count(), 1);
    r.git(&["config", "core.worktree", out.root().to_str().unwrap()]);
    let err = rev(root, "HEAD").unwrap_err();
    assert!(err.to_string().contains("worktree-relative prefix"));
    Ok(())
}

#[cfg(unix)]
#[rstest]
#[case::alias(b"src\\app.ts", false)]
#[case::encoding(b"bad\xff.rs", false)]
#[case::asset(b"asset\\raw.bin", true)]
fn unusual_paths(#[case] name: &[u8], #[case] valid: bool) -> anyhow::Result<()> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let r = TestRepo::new();
    write_minimal_workspace(&r);
    let mut e = open_engine(&r);
    e.refresh_if_stale()?;
    r.write("src/app.ts", "export const x=1;");
    let root = r.root();
    fs::write(root.join(OsStr::from_bytes(name)), "fn hidden(){}")?;
    let git = GitRepo::new(root);
    let cfg = ael_langs::builtins().config_from_ignore_patterns(&[]);
    assert_eq!(git.index_worktree(&cfg).is_ok(), valid);
    if !valid {
        assert!(git.repo_files().is_err());
        assert!(ael_engine::collect_auto_ignores(root, &[]).is_err());
        assert!(ael_engine::scan_summary(root).is_err());
        assert!(e.check(&accepted_opts()).is_err());
        assert!(e.cached_index().unwrap().contains_file("src/lib.rs"));
    }
    r.git(&["add", "-A"]);
    r.git(&["commit", "-m", "special"]);
    for (dir, path) in [(root, "src/app.ts"), (&r.path("src"), "lib.rs")] {
        let g = GitRepo::new(dir);
        for idx in [g.index_worktree(&cfg), g.index_revision(&cfg, "HEAD")] {
            let expected = (valid || dir != root).then_some(true);
            assert_eq!(idx.ok().map(|i| i.contains_file(path)), expected);
        }
    }
    Ok(())
}

#[rstest]
#[case::worktree(0, "old")]
#[case::revision(1, "new")]
fn snapshot(#[case] history: usize, #[case] missing: &str) -> anyhow::Result<()> {
    let mut r = TestRepo::new();
    files(&r, "old/x plain pyproject.toml vendor/x.ts");
    fixture!(r,
        "package.json" => "{",
        "gen/Cargo.toml" => "[",
        "target/Cargo.toml" => "[",
        "a.rs" => "fn a(){}",
        "c.py" => "pass",
        "Cargo.toml" => "[package]\nname='demo'",
        "b.ts" => "import './vendor/x';",
    );
    r.write_bytes("a.c", b"/*\xff*/\nint answer(void){return 42;}");
    r.commit("mixed");
    fs::rename(r.path("old"), r.path("new"))?;
    let git = GitRepo::new(r.root());
    let index = |c| [git.index_worktree(c), git.index_revision(c, "HEAD")];
    let config = || ael_langs::builtins().config_from_ignore_patterns(&["gen/**".into()]);
    let paths = [".", "old", "new", "plain"].map(String::from);
    let roots = [("python".into(), paths.into())].into();
    let c = config().try_with_source_roots(&roots).unwrap();
    let idx = index(&c).into_iter().nth(history).unwrap()?;
    let absent = &idx.missing_source_roots()["python"];
    assert_eq!(absent, &[missing, "plain"].map(RepoPath::new));
    assert_eq!(idx.resolve("answer").count(), 1);
    assert!(idx.contains_file("a.c"));
    assert_eq!(idx.manifest_issues().count(), 2);
    let rust = ael_langs::builtins().language_id("rust").unwrap();
    let c = config().with_languages(ael_langs::builtins().select_languages([rust].into())?);
    let i = index(&c).into_iter().nth(history).unwrap()?;
    assert_eq!(i.manifest_issues().count(), 1);
    assert!(i.contains_file("a.rs") && !i.contains_file("b.ts") && !i.contains_file("c.py"));
    r.remove("vendor/x.ts").write("extra.rs", "fn extra(){}");
    r.commit("remove probe");
    let git = GitRepo::new(r.root());
    let cache = LoweringCache::default();
    for (rev, status, count) in [("HEAD~1", ProbeOnly, 4), ("HEAD", Absent, 5)] {
        let idx = git.index_revision_with_cache(&config(), rev, &cache)?;
        assert!(idx.probe("vendor/x.ts") == status && !idx.contains_file("vendor/x.ts"));
        assert_eq!(cache.lowering_count(), count);
    }
    Ok(())
}

#[test]
fn rejected_manifests_and_lossy_sources() -> anyhow::Result<()> {
    let mut r = TestRepo::new();
    write_minimal_workspace(&r);
    crate::index_config::configure(&r, "experimental=['lang:solidity']");
    let base = GitRev::parse(r.commit("base"))?;
    let invalid = "[project]\nversion='invalid'\ndependencies=[1]";
    let bad = [
        ("Cargo.toml", "[package"),
        ("go.mod", "module \""),
        ("pyproject.toml", "[project"),
        ("package.json", "{"),
        ("go.work", "use ("),
        ("app/go.work", "use \"unterminated"),
        ("lib/go.work", "use ./one ./two"),
        ("pkg/pyproject.toml", invalid),
        ("foundry.toml", "[profile.default"),
        ("remappings.txt", ""),
    ];
    for (p, s) in bad {
        r.write(p, s);
    }
    r.write_bytes("remappings.txt", &[0xff]);
    let paths = bad.map(|(p, _)| p);
    let mut e = crate::assert_rejected_manifests(&mut r, &base, &paths);
    let idx = e.cached_index().unwrap();
    assert!(idx.manifest_issues().any(|i| i.path == "pyproject.toml"));
    for p in paths {
        r.remove(p);
    }
    r.write("package.json", "{}").write("go.work", "use .");
    let report = e.check(&accepted_opts())?;
    crate::assert_no_rule(report.diagnostics(), IndexManifestRejected, "fixed");
    r.write("src/recovery.ts", "export const incomplete = ;");
    let base = GitRev::parse(r.commit("base"))?;
    let p = "src/latin1.c";
    r.write_bytes(p, b"/* caf\xe9 */\nint answer(void){return 42;}");
    let head = GitRev::parse(r.commit("head"))?;
    let warning = |d: &ael_model::Diagnostic| {
        let decoded = d.rule == IndexSourceDecoded && d.severity == Warning;
        decoded && d.loc.as_ref().unwrap().file == Path::new(p)
    };
    let check = e.check(&accepted_opts())?;
    let ds = check.diagnostics();
    assert_eq!(ds.iter().filter(|d| warning(d)).count(), 1);
    let idx = e.cached_index().unwrap();
    assert_eq!(idx.resolve("answer").count(), 1);
    assert!(idx.lower_issues().map(|i| i.file.as_str()).eq([p]));
    for target in crate::snapshots(head.clone()) {
        let ds = e.diff(&base, &target)?.drift_findings;
        assert_eq!(ds.iter().filter(|d| warning(d)).count(), 1);
    }
    r.write(p, "/* café */\nint answer(void){return 42;}");
    let check = e.check(&accepted_opts())?;
    assert!(!check.diagnostics().iter().any(|d| warning(d)));
    let diff = e.diff(&head, &Worktree)?;
    assert!(!diff.drift_findings.iter().any(warning));
    Ok(())
}
#[test]
fn language_toggle() -> anyhow::Result<()> {
    let mut r = TestRepo::new();
    write_minimal_workspace(&r);
    let base = GitRev::parse(r.commit("base"))?;
    r.write("Main.java", "import lib.Store; class Main {}")
        .write("Store.java", "package lib; public class Store {}")
        .write("tests/Check.java", "class Check {}");
    let mut e = open_engine(&r);
    e.refresh_if_stale()?;
    assert_eq!(e.lowering_count(), 1);
    let java = "experimental=['lang:java']";
    for (setting, enabled) in [(java, true), ("", false), (java, true)] {
        crate::index_config::configure(&r, setting);
        e.refresh_if_stale()?;
        let mut cold = open_engine(&r);
        cold.refresh_if_stale()?;
        let i = e.cached_index().unwrap();
        assert!(i.same_state(cold.cached_index().unwrap()));
        assert!(i.contains_file("src/lib.rs") && !i.contains_file("tests/Check.java"));
        assert_eq!(i.contains_file("Main.java"), enabled);
        assert_eq!(i.has_indexed("tests/Check.java"), enabled);
        let imports = i.file_imports("Main.java");
        let files = imports.map(|s| i.resolve_import_targets(s));
        assert!(files.eq(enabled.then_some(vec!["Store.java"])));
        assert_eq!(e.lowering_count(), 4);
    }
    e.diff(&base, &Revision(GitRev::parse(r.commit("head"))?))?;
    assert_eq!(e.lowering_count(), 4);
    Ok(())
}

#[cfg(unix)]
#[test]
fn unavailable_probe() -> anyhow::Result<()> {
    let mut r = TestRepo::new();
    let p = "private/hidden.ts";
    let spec = kcl(r#"
ael.Component("caller") { title="Caller", statement="Caller", forbids=[ref.component("private")] }
ael.Component("private") { title="Private", statement="Private" }
impl.Bind(ref.component("caller")) { owns=[impl.glob("src/**")] }
impl.Bind(ref.component("private")) { owns=[impl.glob("private/**")] }
"#);
    r.with_kcl_mod("repo", &[]).spec("system.k", &spec);
    fixture!(r,
        "src/main.ts" => "import '../private/hidden';",
        "private/known.ts" => "",
        ".gitignore" => p,
    );
    let base = GitRev::parse(r.commit("base"))?;
    let out = TestRepo::non_git();
    out.write("secret.ts", "export {};");
    std::os::unix::fs::symlink(out.path("secret.ts"), r.path(p))?;
    let mut e = open_engine(&r);
    let check = e.check(&accepted_opts())?;
    crate::assert_diag(check.diagnostics(), SpecSchema, Some(Warning), p, p);
    let diff = e.diff(&base, &Worktree)?;
    crate::assert_diag(&diff.drift_findings, SpecSchema, Some(Warning), p, p);
    let old = e.cached_index().unwrap().clone();
    r.remove(p).write(p, "export {};");
    let check = e.check(&accepted_opts())?;
    let idx = e.cached_index().unwrap();
    assert_eq!((old.probe(p), idx.probe(p)), (Unavailable, ProbeOnly));
    assert!(idx.routing_affected(&old, &[]).contains("src/main.ts"));
    crate::assert_diag(check.diagnostics(), ArchForbiddenDep, None, "", p);
    let diff = e.diff(&base, &Worktree)?;
    crate::assert_diag(&diff.drift_findings, ArchForbiddenDep, None, "", p);
    Ok(())
}
