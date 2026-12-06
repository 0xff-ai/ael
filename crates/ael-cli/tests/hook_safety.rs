use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Output};

use ael_testkit::TestRepo;

const AEL: &str = env!("CARGO_BIN_EXE_ael");
const CALLER: &str = "src/caller/index.ts";
const CLEAN: &str = "export const caller = true;\n";
const EDIT: &str = "export const caller = false;\n";
const FORBIDDEN: &str =
    "import { legacy } from '../legacy/index';\nexport const caller = legacy;\n";
const HOOK: &str = ".git/hooks/pre-commit";

fn boundary_repo() -> TestRepo {
    let repo = TestRepo::new();
    repo.with_kcl_mod("fixture", &[])
        .write(CALLER, CLEAN)
        .write("src/legacy/index.ts", "export const legacy = true;\n")
        .spec(
            "system.k",
            r#"import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Independent caller."
    forbids = [ael.Forbid(ref.component("legacy")) {
        per = [ref.constraint("standalone")]
        reason = "Keep the caller independent."
    }]
}
ael.Component("legacy") { title = "Fixture", statement = "Legacy services." }
ael.Constraint("standalone") {
    category = "platform"
    title = "Fixture", statement = "Use standalone services."
    scope = [ref.component("caller")]
}
impl.Bind(ref.component("caller")) { owns = [impl.glob("src/caller/**")] }
impl.Bind(ref.component("legacy")) { owns = [impl.glob("src/legacy/**")] }
"#,
        );
    repo
}

fn command(repo: &TestRepo, bin: &str, tmp: &Path) -> Command {
    let mut command = Command::new(bin);
    command
        .current_dir(repo.root())
        .env("TMPDIR", tmp)
        .env("AEL_NO_DAEMON", "1")
        .env_remove("AEL_BASE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "AEL Test")
        .env("GIT_AUTHOR_EMAIL", "test@ael.dev")
        .env("GIT_COMMITTER_NAME", "AEL Test")
        .env("GIT_COMMITTER_EMAIL", "test@ael.dev");
    command
}

fn run(repo: &TestRepo, bin: &str, args: &[&str], tmp: &Path) -> Output {
    command(repo, bin, tmp).args(args).output().unwrap()
}

fn install(repo: &TestRepo, tmp: &Path) {
    let out = run(
        repo,
        AEL,
        &["hook", "install", "git-pre-commit", "--bin", AEL],
        tmp,
    );
    assert!(out.status.success(), "{}", diagnostics(&out));
}

fn commit(repo: &TestRepo, tmp: &Path) -> Output {
    run(
        repo,
        "git",
        &["commit", "--allow-empty", "-m", "fixture"],
        tmp,
    )
}

fn committed_boundary(tmp: &Path) -> TestRepo {
    let repo = boundary_repo();
    repo.git(&["add", "."]);
    let out = commit(&repo, tmp);
    assert!(out.status.success(), "{}", diagnostics(&out));
    repo
}

fn diagnostics(out: &Output) -> String {
    format!(
        "{}\n{}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn assert_forbidden(out: &Output) {
    assert!(!out.status.success(), "{}", diagnostics(out));
    assert!(
        diagnostics(out).contains("arch/forbidden-dep"),
        "{}",
        diagnostics(out)
    );
}

#[test]
fn commit_rejects_staged_violation_with_clean_worktree() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = committed_boundary(tmp.path());
    install(&repo, tmp.path());
    repo.write(CALLER, FORBIDDEN).git(&["add", CALLER]);
    repo.write(CALLER, CLEAN);
    let head = repo.git(&["rev-parse", "HEAD"]).stdout;

    assert_forbidden(&commit(&repo, tmp.path()));

    assert_eq!(repo.git(&["rev-parse", "HEAD"]).stdout, head);
    assert_eq!(
        repo.git(&["show", &format!(":{CALLER}")]).stdout,
        FORBIDDEN.as_bytes()
    );
    assert_eq!(fs::read_to_string(repo.path(CALLER)).unwrap(), CLEAN);
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn commit_accepts_clean_index_with_unstaged_violation() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = committed_boundary(tmp.path());
    install(&repo, tmp.path());
    repo.write(CALLER, EDIT).git(&["add", CALLER]);
    repo.write(CALLER, FORBIDDEN);

    let out = commit(&repo, tmp.path());
    assert!(out.status.success(), "{}", diagnostics(&out));
    assert_eq!(
        repo.git(&["show", &format!("HEAD:{CALLER}")]).stdout,
        EDIT.as_bytes()
    );
    assert_eq!(
        repo.git(&["show", &format!(":{CALLER}")]).stdout,
        EDIT.as_bytes()
    );
    assert_eq!(fs::read_to_string(repo.path(CALLER)).unwrap(), FORBIDDEN);
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn regular_hook_stages_generated_source_before_ael_checks_the_index() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = committed_boundary(tmp.path());
    let script = format!(
        "#!/bin/sh -e\ncat generated.txt > {CALLER}\ngit add {CALLER}\ntest ! -f fail-hook\necho generator-succeeded >&2\nexit 0"
    );
    repo.write(HOOK, &script);
    fs::set_permissions(repo.path(HOOK), fs::Permissions::from_mode(0o755)).unwrap();
    install(&repo, tmp.path());
    let head = repo.git(&["rev-parse", "HEAD"]).stdout;

    repo.write("generated.txt", FORBIDDEN);
    assert_forbidden(&commit(&repo, tmp.path()));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]).stdout, head);
    assert_eq!(
        repo.git(&["show", &format!(":{CALLER}")]).stdout,
        FORBIDDEN.as_bytes()
    );

    repo.write("generated.txt", EDIT);
    let clean = commit(&repo, tmp.path());
    assert!(clean.status.success(), "{}", diagnostics(&clean));
    assert_eq!(
        repo.git(&["show", &format!("HEAD:{CALLER}")]).stdout,
        EDIT.as_bytes()
    );

    let head = repo.git(&["rev-parse", "HEAD"]).stdout;
    repo.write("generated.txt", FORBIDDEN)
        .write("fail-hook", "");
    let failed = commit(&repo, tmp.path());
    assert!(!failed.status.success(), "{}", diagnostics(&failed));
    assert!(failed.stdout.is_empty(), "{}", diagnostics(&failed));
    assert!(failed.stderr.is_empty(), "{}", diagnostics(&failed));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]).stdout, head);

    let out = run(
        &repo,
        AEL,
        &["hook", "uninstall", "git-pre-commit"],
        tmp.path(),
    );
    assert!(out.status.success(), "{}", diagnostics(&out));
    assert_eq!(fs::read(repo.path(HOOK)).unwrap(), script.as_bytes());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn regular_hook_keeps_its_non_shell_interpreter() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = committed_boundary(tmp.path());
    let script = "#!/bin/cat\ninterpreter output\n";
    repo.write(HOOK, script);
    fs::set_permissions(repo.path(HOOK), fs::Permissions::from_mode(0o755)).unwrap();
    install(&repo, tmp.path());

    repo.write(CALLER, FORBIDDEN).git(&["add", CALLER]);
    let out = commit(&repo, tmp.path());
    assert_forbidden(&out);
    assert!(diagnostics(&out).contains(script), "{}", diagnostics(&out));
}

#[test]
fn first_commit_checks_staged_sources_and_cleans_up_an_empty_index() {
    let repo = boundary_repo();
    repo.write("src/caller/other.ts", "export const other = true;\n");
    let tmp = tempfile::tempdir().unwrap();
    install(&repo, tmp.path());

    let empty = commit(&repo, tmp.path());
    assert!(!empty.status.success(), "{}", diagnostics(&empty));
    assert!(
        diagnostics(&empty).contains("no `.ael/`"),
        "{}",
        diagnostics(&empty)
    );
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);

    repo.write(CALLER, FORBIDDEN).git(&["add", "."]);
    assert_forbidden(&commit(&repo, tmp.path()));
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);

    repo.write(CALLER, CLEAN).git(&["add", CALLER]);
    let out = commit(&repo, tmp.path());
    assert!(out.status.success(), "{}", diagnostics(&out));
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);

    repo.git(&["rm", "--cached", CALLER]);
    repo.write(CALLER, FORBIDDEN);
    let deletion = commit(&repo, tmp.path());
    assert!(deletion.status.success(), "{}", diagnostics(&deletion));
    assert!(
        !repo
            .git_raw(&["cat-file", "-e", &format!("HEAD:{CALLER}")])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(repo.path(CALLER)).unwrap(), FORBIDDEN);
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn managing_a_shared_hook_preserves_the_other_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let repo_a = committed_boundary(tmp.path());
    let repo_b = TestRepo::new();
    let shared = tmp.path().join("user's pre-commit");
    let script = b"#!/bin/sh\necho shared-user-hook >&2\n";
    fs::write(&shared, script).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o755)).unwrap();
    // Both TempDirs are siblings, so exercise a relative symlink in A.
    let relative = Path::new("../../..")
        .join(shared.parent().unwrap().file_name().unwrap())
        .join(shared.file_name().unwrap());
    fs::create_dir_all(repo_a.path(".git/hooks")).unwrap();
    fs::create_dir_all(repo_b.path(".git/hooks")).unwrap();
    symlink(&relative, repo_a.path(HOOK)).unwrap();
    symlink(&shared, repo_b.path(HOOK)).unwrap();
    let baseline = commit(&repo_b, tmp.path());
    assert!(baseline.status.success(), "{}", diagnostics(&baseline));
    assert!(diagnostics(&baseline).contains("shared-user-hook"));

    install(&repo_a, tmp.path());
    assert_eq!(fs::read(&shared).unwrap(), script);
    let b = commit(&repo_b, tmp.path());
    assert!(b.status.success(), "{}", diagnostics(&b));
    assert!(diagnostics(&b).contains("shared-user-hook"));
    let a = commit(&repo_a, tmp.path());
    assert!(a.status.success(), "{}", diagnostics(&a));
    assert!(diagnostics(&a).contains("shared-user-hook"));
    repo_a.write(CALLER, FORBIDDEN).git(&["add", CALLER]);
    repo_a.write(CALLER, CLEAN);
    assert_forbidden(&commit(&repo_a, tmp.path()));

    let out = run(
        &repo_a,
        AEL,
        &["hook", "uninstall", "git-pre-commit"],
        tmp.path(),
    );
    assert!(out.status.success(), "{}", diagnostics(&out));
    assert_eq!(fs::read_link(repo_a.path(HOOK)).unwrap(), relative);
    assert_eq!(fs::read_link(repo_b.path(HOOK)).unwrap(), shared);
    assert_eq!(fs::read(&shared).unwrap(), script);
    for repo in [&repo_a, &repo_b] {
        let out = commit(repo, tmp.path());
        assert!(out.status.success(), "{}", diagnostics(&out));
        assert!(diagnostics(&out).contains("shared-user-hook"));
    }
}

#[test]
fn managing_mcp_refuses_to_edit_a_custom_ael_server() {
    let repo = TestRepo::new();
    let tmp = tempfile::tempdir().unwrap();
    let custom = b"{ \"mcpServers\": { \"ael\": { \"command\": \"custom-ael\", \"args\": [\"mcp\"], \"env\": { \"MODE\": \"local\" } } } }\n";
    repo.write_bytes(".mcp.json", custom);

    for operation in ["install", "uninstall"] {
        let out = run(
            &repo,
            AEL,
            &["hook", operation, "all", "--with-mcp"],
            tmp.path(),
        );
        assert!(!out.status.success(), "{}", diagnostics(&out));
        assert!(
            diagnostics(&out)
                .contains("mcpServers.ael contains a custom configuration; leaving it intact"),
            "{}",
            diagnostics(&out)
        );
        assert_eq!(fs::read(repo.path(".mcp.json")).unwrap(), custom);
    }
}

#[test]
fn ael_architect_commit_accepts_a_valid_policy_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = committed_boundary(tmp.path());
    install(&repo, tmp.path());
    let spec_path = ".ael/system.k";
    let initial = fs::read_to_string(repo.path(spec_path)).unwrap();
    let edit = initial.replace("Independent caller.", "Caller stays independent.");
    repo.write(spec_path, &edit).git(&["add", spec_path]);
    repo.write(spec_path, &initial);

    let refused = commit(&repo, tmp.path());
    assert_eq!(refused.status.code(), Some(1), "{}", diagnostics(&refused));
    assert!(
        diagnostics(&refused).contains("model/readonly-spec")
            && diagnostics(&refused).contains("git -c ael.architect=true commit"),
        "{}",
        diagnostics(&refused)
    );
    let accepted = run(
        &repo,
        "git",
        &[
            "-c",
            "ael.architect=true",
            "commit",
            "-m",
            "update architecture",
        ],
        tmp.path(),
    );
    assert!(accepted.status.success(), "{}", diagnostics(&accepted));
    assert_eq!(
        repo.git(&["show", "HEAD:.ael/system.k"]).stdout,
        edit.as_bytes()
    );
    assert_eq!(fs::read_to_string(repo.path(spec_path)).unwrap(), initial);
}

#[test]
fn accepted_spec_commits_run_a_strict_check_and_other_commits_do_not() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = boundary_repo();
    let spec_path = ".ael/system.k";
    let orphan = "ael.Requirement(\"orphan\") { title = \"Fixture\", statement = \"Nothing satisfies this.\" }\n";
    let initial = fs::read_to_string(repo.path(spec_path)).unwrap() + orphan;
    repo.write(spec_path, &initial).git(&["add", "."]);
    let out = commit(&repo, tmp.path());
    assert!(out.status.success(), "{}", diagnostics(&out));
    install(&repo, tmp.path());

    repo.write(CALLER, EDIT).git(&["add", CALLER]);
    let plain = commit(&repo, tmp.path());
    assert!(plain.status.success(), "{}", diagnostics(&plain));
    assert!(
        diagnostics(&plain).contains("lint/orphan-requirement"),
        "{}",
        diagnostics(&plain)
    );

    let edit = initial.replace("Independent caller.", "Caller stays independent.");
    repo.write(spec_path, &edit).git(&["add", spec_path]);
    let head = repo.git(&["rev-parse", "HEAD"]).stdout;
    let strict = run(
        &repo,
        "git",
        &[
            "-c",
            "ael.architect=true",
            "commit",
            "-m",
            "reword the caller",
        ],
        tmp.path(),
    );
    assert!(!strict.status.success(), "{}", diagnostics(&strict));
    assert!(
        diagnostics(&strict).contains("lint/orphan-requirement")
            && !diagnostics(&strict).contains("model/readonly-spec"),
        "{}",
        diagnostics(&strict)
    );
    assert_eq!(repo.git(&["rev-parse", "HEAD"]).stdout, head);
}

#[test]
fn git_hook_reads_the_base_from_ael_base() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = committed_boundary(tmp.path());
    let spec_path = ".ael/system.k";
    let edit = fs::read_to_string(repo.path(spec_path))
        .unwrap()
        .replace("Independent caller.", "Caller stays independent.");
    repo.write(spec_path, &edit).git(&["add", spec_path]);
    let out = commit(&repo, tmp.path());
    assert!(out.status.success(), "{}", diagnostics(&out));
    install(&repo, tmp.path());

    repo.write(CALLER, EDIT).git(&["add", CALLER]);
    let against_older_base = command(&repo, "git", tmp.path())
        .env("AEL_BASE", "HEAD~1")
        .args(["commit", "-m", "edit the caller"])
        .output()
        .unwrap();
    assert!(
        !against_older_base.status.success()
            && diagnostics(&against_older_base).contains("model/readonly-spec"),
        "{}",
        diagnostics(&against_older_base)
    );
    let against_head = commit(&repo, tmp.path());
    assert!(
        against_head.status.success(),
        "{}",
        diagnostics(&against_head)
    );
}

/// `setsid -c` (util-linux) gives the commit a controlling terminal, so the hook can ask.
#[cfg(target_os = "linux")]
#[test]
fn spec_commit_at_a_terminal_asks_to_accept() {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use std::io::{Read as _, Write as _};

    for (answer, accepted) in [("y\n", true), ("n\n", false)] {
        let tmp = tempfile::tempdir().unwrap();
        let repo = committed_boundary(tmp.path());
        install(&repo, tmp.path());
        let spec_path = ".ael/system.k";
        let initial = fs::read_to_string(repo.path(spec_path)).unwrap();
        let edit = initial.replace("Independent caller.", "Caller stays independent.");
        repo.write(spec_path, &edit).git(&["add", spec_path]);

        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let name = ptsname(&master, Vec::new()).unwrap();
        let terminal = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(name.to_str().unwrap())
            .unwrap();
        let mut master = fs::File::from(master);
        master.write_all(answer.as_bytes()).unwrap();
        let mut reader = master.try_clone().unwrap();
        let shown = std::thread::spawn(move || {
            let mut shown = Vec::new();
            // Reading the closed terminal ends with EIO after its buffered output.
            let _ = reader.read_to_end(&mut shown);
            String::from_utf8_lossy(&shown).into_owned()
        });
        let out = command(&repo, "setsid", tmp.path())
            .args(["-c", "git", "commit", "-m", "update architecture"])
            .stdin(terminal.try_clone().unwrap())
            .stderr(terminal)
            .output()
            .unwrap();
        let shown = shown.join().unwrap();

        assert!(shown.contains("Accept as architect? [y/N]"), "{shown}");
        assert_eq!(
            out.status.success(),
            accepted,
            "{answer:?}: {out:?}\n{shown}"
        );
        let committed = repo.git(&["show", "HEAD:.ael/system.k"]).stdout;
        let want = if accepted { &edit } else { &initial };
        assert_eq!(committed, want.as_bytes(), "{answer:?}");
    }
}

#[test]
fn accepting_a_spec_commit_still_blocks_other_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = committed_boundary(tmp.path());
    install(&repo, tmp.path());
    let spec_path = ".ael/system.k";
    let initial = fs::read_to_string(repo.path(spec_path)).unwrap();
    repo.write(
        spec_path,
        &initial.replace("Independent caller.", "Caller stays independent."),
    )
    .write(CALLER, FORBIDDEN)
    .git(&["add", "."]);
    let head = repo.git(&["rev-parse", "HEAD"]).stdout;

    let out = run(
        &repo,
        "git",
        &[
            "-c",
            "ael.architect=true",
            "commit",
            "-m",
            "spec and violation",
        ],
        tmp.path(),
    );
    assert_forbidden(&out);
    assert!(
        !diagnostics(&out).contains("model/readonly-spec"),
        "{}",
        diagnostics(&out)
    );
    assert_eq!(repo.git(&["rev-parse", "HEAD"]).stdout, head);
}

#[test]
fn custom_hooks_path_is_the_hook_git_executes() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = committed_boundary(tmp.path());
    repo.git(&["config", "core.hooksPath", ".githooks"]);
    install(&repo, tmp.path());
    assert!(!repo.path(HOOK).exists());
    assert!(repo.path(".githooks/pre-commit").is_file());

    let status = run(&repo, AEL, &["hook", "status", "--json"], tmp.path());
    assert!(status.status.success(), "{}", diagnostics(&status));
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["git_pre_commit"]["state"], "installed", "{status}");
    assert_eq!(
        status["git_pre_commit"]["path"],
        repo.path(".githooks/pre-commit").to_str().unwrap()
    );
    repo.write(CALLER, FORBIDDEN).git(&["add", CALLER]);
    repo.write(CALLER, CLEAN);
    assert_forbidden(&commit(&repo, tmp.path()));

    let out = run(
        &repo,
        AEL,
        &["hook", "uninstall", "git-pre-commit"],
        tmp.path(),
    );
    assert!(out.status.success(), "{}", diagnostics(&out));
    let out = commit(&repo, tmp.path());
    assert!(out.status.success(), "{}", diagnostics(&out));
}

#[test]
fn checkout_filters_cannot_hide_a_staged_violation() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = committed_boundary(tmp.path());
    install(&repo, tmp.path());

    repo.write(CALLER, FORBIDDEN).git(&["add", CALLER]);
    repo.write(CALLER, CLEAN)
        .write(".git/info/attributes", "*.ts filter=hide\n")
        .git(&["config", "filter.hide.smudge", "sed '/^import /d'"]);
    assert_forbidden(&commit(&repo, tmp.path()));
}

#[test]
fn hooks_path_outside_the_repository_is_left_intact() {
    let repo = TestRepo::new();
    let tmp = tempfile::tempdir().unwrap();
    install(&repo, tmp.path());
    let shared = tmp.path().join("pre-commit");
    let user_hook = b"#!/bin/sh\nexit 0\n";
    fs::write(&shared, user_hook).unwrap();
    symlink(tmp.path(), repo.path(".githooks")).unwrap();
    repo.git(&["config", "core.hooksPath", ".githooks"]);

    for operation in ["install", "uninstall"] {
        let out = run(
            &repo,
            AEL,
            &["hook", operation, "git-pre-commit"],
            tmp.path(),
        );
        assert!(!out.status.success(), "{}", diagnostics(&out));
        assert!(diagnostics(&out).contains("repository-local core.hooksPath"));
        assert_eq!(fs::read(&shared).unwrap(), user_hook);
    }

    let out = run(&repo, AEL, &["hook", "status", "--json"], tmp.path());
    assert!(out.status.success(), "{}", diagnostics(&out));
    let status: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(status["git_pre_commit"]["state"], "stale", "{status}");
}
