//! `ael vet` prints a continuation command (`next_command`) the reader is expected to copy
//! into a shell. Every argument in it has to survive that copy: a component name with a space
//! stays one argument, and an ordinary one is printed unchanged.

use std::process::Command;

use ael_engine::{Engine, EngineConfig, VetOptions};

use crate::fixture_path;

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

#[test]
fn vet_continuation_command_round_trips_through_a_shell() {
    let repo = ael_testkit::TestRepo::non_git();
    repo.with_kcl_mod("paging", &[]).copy_dir(fixture_path(
        "continuation_commands/vet_continuation_command_round_trips_through_a_shell",
    ));
    let mut engine = Engine::new(EngineConfig::new(repo.root())).expect("engine");
    let report = engine
        .vet(&VetOptions {
            components: vec!["plain".to_owned()],
            section: Some("coverage".to_owned()),
            limit: 1,
            ..Default::default()
        })
        .expect("vet");
    let command = report
        .unowned_prefixes
        .next_command
        .expect("two unowned prefixes and limit 1 continue");

    assert_eq!(
        shell_words(&command),
        [
            "ael",
            "vet",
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

#[test]
fn vet_suppresses_sole_file_evidence_only_for_purposed_non_ast_verifiers() {
    use ael_engine::Question;

    let repo = ael_testkit::TestRepo::non_git();
    repo.with_kcl_mod("redis_like", &[]).copy_dir(fixture_path(
        "continuation_commands/vet_suppresses_sole_file_evidence_only_for_purposed_non_ast_verifiers",
    ));

    let mut engine = Engine::new(EngineConfig::new(repo.root())).expect("engine");
    let report = engine
        .vet(&VetOptions {
            limit: 20,
            ..Default::default()
        })
        .expect("vet");

    let sole_files: Vec<&str> = report
        .questions
        .items
        .iter()
        .filter_map(|q| match q {
            Question::SoleFileEvidence { file, .. } => Some(file.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        sole_files,
        ["tests/unit/ast_suite.c", "tests/unit/raw.tcl"],
        "purposed non-AST .tcl verifier should not trigger vet/sole-file-evidence, while AST files and unpurposed files still do: {:?}",
        report.questions.items
    );

    let evidence_files: Vec<&str> = report
        .evidence
        .items
        .iter()
        .map(|row| row.file.as_str())
        .collect();
    assert_eq!(
        evidence_files,
        [
            "tests/unit/ast_suite.c",
            "tests/unit/expire.tcl",
            "tests/unit/raw.tcl",
        ],
        "`ael vet --section evidence` retains all whole-file evidence claims for review"
    );
}

#[test]
fn ignored_test_imports_use_the_loaded_snapshot() {
    use ael_testkit::middleware::{AUTH, AUTH_TEST, middleware_repo};

    let repo = middleware_repo();
    let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
    engine.edit_contracts(&[AUTH.into()]).unwrap();
    let index = engine.cached_index().unwrap();
    assert!(!index.contains_file(AUTH_TEST));
    let bound = ael_engine::BoundWorkspace::new(
        repo.root(),
        &engine.cached_workspace().unwrap().graph,
        index,
    );
    repo.write(AUTH_TEST, "export {};\n");

    let contract = ael_engine::EditContract::for_path(&bound, None, AUTH_TEST).unwrap();
    assert_eq!(contract.under_test, [AUTH]);
}
