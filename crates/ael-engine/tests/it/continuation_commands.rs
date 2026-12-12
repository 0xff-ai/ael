//! `ael scan` and `ael reconcile` print a continuation command (`next_command`) the reader is
//! expected to copy into a shell. Every argument in it has to survive that copy: a path or a
//! component name with a space stays one argument, and an ordinary one is printed unchanged.

use std::path::Path;
use std::process::Command;

use ael_engine::{Engine, EngineConfig, ReconcileOptions, ScanGroupBy, ScanOptions};

/// The arguments a POSIX shell would pass for `command`, without running the program.
fn shell_words(command: &str) -> Vec<String> {
    let script = format!("set -- {command}; printf '%s\\n' \"$@\"");
    let out = Command::new("sh")
        .args(["-c", &script])
        .output()
        .expect("run sh");
    assert!(
        out.status.success(),
        "sh rejected `{command}`: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("sh stdout is UTF-8")
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A repository whose source tree has a directory with a space in its name.
fn repo_with_spaced_dir() -> ael_testkit::TestRepo {
    let repo = ael_testkit::TestRepo::non_git();
    for (rel, body) in [
        ("src/spec dir/a.ts", "export const a = 1;\n"),
        ("src/spec dir/b.ts", "export const b = 2;\n"),
        ("src/spec dir/c.ts", "export const c = 3;\n"),
        ("src/plain/d.ts", "export const d = 4;\n"),
        ("src/plain/e.ts", "export const e = 5;\n"),
    ] {
        repo.write(rel, body);
    }
    repo
}

/// One `groups` page per file, so the section always has a continuation command.
fn scan_groups_command(root: &Path, path: &str) -> String {
    let mut engine = Engine::new(EngineConfig::new(root)).expect("engine");
    let report = engine
        .scan_report(&ScanOptions {
            group_by: ScanGroupBy::File,
            path: Some(path.to_owned()),
            limit: 1,
            ..Default::default()
        })
        .expect("scan");
    report
        .groups
        .next_command
        .expect("a path with three files and limit 1 continues")
}

#[test]
fn scan_continues_a_path_with_a_space_as_one_argument() {
    let repo = repo_with_spaced_dir();
    let command = scan_groups_command(repo.root(), "src/spec dir");

    assert!(command.contains("'src/spec dir'"), "{command}");
    assert_eq!(
        shell_words(&command),
        [
            "ael",
            "scan",
            "--section",
            "groups",
            "--offset",
            "1",
            "--limit",
            "1",
            "--group-by",
            "file",
            "--path",
            "src/spec dir",
        ]
    );
}

#[test]
fn scan_continues_an_ordinary_path_unchanged() {
    let repo = repo_with_spaced_dir();
    let command = scan_groups_command(repo.root(), "src/plain");

    assert_eq!(
        command,
        "ael scan --section groups --offset 1 --limit 1 --group-by file --path src/plain"
    );
}

#[test]
fn reconcile_continuation_command_round_trips_through_a_shell() {
    let repo = repo_with_spaced_dir();
    repo.with_kcl_mod("paging", &[])
        .spec(
            "system.k",
            "ael.Component(\"plain\") {\n    title = \"Plain\"\n    statement = \"Plain sources.\"\n}\n",
        );
    let mut engine = Engine::new(EngineConfig::new(repo.root())).expect("engine");
    let report = engine
        .reconcile(&ReconcileOptions {
            components: vec!["plain".to_owned()],
            section: Some("coverage".to_owned()),
            limit: 1,
            ..Default::default()
        })
        .expect("reconcile");
    let command = report
        .unowned_prefixes
        .next_command
        .expect("two unowned prefixes and limit 1 continue");

    assert_eq!(
        shell_words(&command),
        [
            "ael",
            "reconcile",
            "--section",
            "coverage",
            "--offset",
            "1",
            "--limit",
            "1",
            "--component",
            "plain",
        ]
    );
}
