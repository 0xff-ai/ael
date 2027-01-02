//! Execute the command and file examples embedded in the README and handbook.

use ael_testkit::TestRepo;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

const README: &str = include_str!("../../../README.md");
const WORKFLOW_GUIDE: &str = include_str!("../../../handbook/workflow.md");

struct Block<'a> {
    lang: &'a str,
    title: Option<&'a str>,
    body: String,
}

fn section(markdown: &str, heading: &str) -> String {
    let mut lines = markdown.lines().skip_while(|line| *line != heading);
    assert!(lines.next().is_some(), "no `{heading}` heading");
    let mut in_fence = false;
    let lines = lines.take_while(|line| {
        if line.starts_with("```") {
            in_fence = !in_fence;
        }
        in_fence || !line.starts_with("## ")
    });
    lines.collect::<Vec<_>>().join("\n") + "\n"
}

fn path_named_above(prose: &str) -> Option<&str> {
    if let Some((_, path)) = prose.strip_suffix("`:").and_then(|s| s.rsplit_once('`')) {
        return Some(path);
    }
    prose
        .split('`')
        .skip(1)
        .step_by(2)
        .find(|s| s.contains('/') && !s.contains(' '))
}

fn fenced_blocks(markdown: &str) -> Vec<Block<'_>> {
    let mut blocks = Vec::new();
    let mut lines = markdown.lines();
    let mut prose = "";
    while let Some(line) = lines.next() {
        let Some(info) = line.strip_prefix("```") else {
            if !line.trim().is_empty() {
                prose = line;
            }
            continue;
        };
        let lang = info.split(' ').next().unwrap();
        let title = info
            .split_once("title=\"")
            .and_then(|(_, s)| s.split_once('"'))
            .map(|(title, _)| title);
        let title = match lang {
            "console" | "text" | "sh" => title,
            _ => title.or_else(|| path_named_above(prose)),
        };
        let mut body = String::new();
        loop {
            let line = lines.next().expect("unclosed fence");
            if line == "```" {
                break;
            }
            body.push_str(line);
            body.push('\n');
        }
        blocks.push(Block { lang, title, body });
    }
    blocks
}

fn printed(root: &Path, command: &str) -> (String, i32) {
    let bin = root.join(".git/doc-example-bin");
    if !bin.join("ael").exists() {
        fs::create_dir_all(&bin).expect("create bin dir");
        symlink(env!("CARGO_BIN_EXE_ael"), bin.join("ael")).expect("link ael");
    }
    let path = std::env::var("PATH").expect("PATH");
    let output = Command::new("sh")
        .args(["-ec", &format!("{{ {command}\n}} 2>&1")])
        .current_dir(root)
        .env("PATH", format!("{}:{path}", bin.display()))
        .envs([
            ("AEL_NO_DAEMON", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_AUTHOR_NAME", "Example"),
            ("GIT_AUTHOR_EMAIL", "example@example.com"),
            ("GIT_COMMITTER_NAME", "Example"),
            ("GIT_COMMITTER_EMAIL", "example@example.com"),
        ])
        .env_remove("AEL_BASE")
        .output()
        .expect("spawn sh");
    (
        String::from_utf8(output.stdout).expect("utf8 output"),
        output.status.code().expect("exit status"),
    )
}

fn trimmed(text: &str) -> String {
    let lines: Vec<_> = text.lines().map(str::trim_end).collect();
    let joined = lines.join("\n");
    joined.trim().to_owned()
}

fn assert_console(root: &Path, body: &str) -> usize {
    let mut status = None;
    let mut count = 0;
    let transcript = body.strip_prefix("$ ").expect("console prompt");
    for entry in transcript.split("\n$ ") {
        let (command, shown) = entry.split_once('\n').unwrap_or((entry, ""));
        if command == "echo $?" {
            assert_eq!(Some(trimmed(shown)), status);
        } else {
            let (actual, code) = printed(root, command);
            assert_eq!(trimmed(&actual), trimmed(shown), "{command}");
            status = Some(code.to_string());
        }
        count += 1;
    }
    count
}

fn assert_example(repo: &TestRepo, markdown: &str) -> (usize, usize) {
    let mut files = 0;
    let mut commands = 0;
    for Block { lang, title, body } in fenced_blocks(markdown) {
        match (lang, title) {
            ("console", _) => commands += assert_console(repo.root(), &body),
            ("text", command) => {
                let (actual, _) = printed(repo.root(), command.expect("text block title"));
                assert!(trimmed(&actual).contains(&trimmed(&body)), "{actual}");
                commands += 1;
            }
            ("sh", _) | (_, None) => {}
            (_, Some(path)) => {
                repo.write(path, &body);
                files += 1;
            }
        }
    }
    (files, commands)
}

fn initialized_repo(sources: &[(&str, &str)]) -> TestRepo {
    let repo = TestRepo::new();
    for &(path, content) in sources {
        repo.write(path, content);
    }
    run(&repo, "ael init", 0);
    repo
}

#[test]
fn readme_example_prints_what_the_readme_shows() {
    let repo = initialized_repo(&[
        ("src/ae.c", "int aeProcessEvents(void) { return 0; }\n"),
        ("src/connection.h", "void connClose(void);\n"),
        (
            "src/networking.c",
            "#include \"connection.h\"\nvoid connClose(void) {}\n",
        ),
    ]);
    let counts = assert_example(&repo, &section(README, "## Example"));
    assert_eq!(counts, (2, 3));
    assert!(repo.path(".ael/system.k").is_file());
}
const QUICK_START_SOURCES: &[(&str, &str)] = &[
    (
        "src/http/routes.ts",
        "import { append } from \"../storage/wal\";\n\nexport function handle(body: string): void {\n  append(body);\n}\n",
    ),
    (
        "src/storage/wal.ts",
        "export function append(entry: string): void {}\n",
    ),
    (
        "src/storage/wal.test.ts",
        "import { append } from \"./wal\";\n\ntest(\"append keeps order\", () => {\n  append(\"x\");\n});\n",
    ),
];
const QUICK_START_SETUP: &str = "ael setup --non-interactive --skills all && ael hook install all";
const QUICK_START_COMMIT: &str =
    "ael vet && ael pin && ael check --strict && git add .ael && git commit -m 'Add AEL spec'";
const QUICK_START_SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref
ael.Component("http") {
    title = "HTTP"
    statement = "HTTP request handling."
    uses = [ref.Component("storage")]
    binds = [impl.Bind {code = [impl.Glob("src/http/**")]}]
}
ael.Component("storage") {
    title = "Storage"
    statement = "Write-ahead log storage."
    forbids = [ref.Component("http")]
    binds = [impl.Bind {code = [impl.Glob("src/storage/**")]}]
}
ael.Operation("append") {
    owner = ref.Component("storage")
    title = "Append"
    statement = "Append an entry to the WAL."
    binds = [
        impl.Bind {
            code = [impl.Symbol("append")]
            verifiers = [impl.File("src/storage/wal.test.ts")]
        }
    ]
}
"#;

fn repo_with_committed_sources() -> TestRepo {
    let mut repo = TestRepo::new();
    for &(path, content) in QUICK_START_SOURCES {
        repo.write(path, content);
    }
    repo.commit("add sources");
    repo
}

fn repo_after_quick_start() -> TestRepo {
    let repo = repo_with_committed_sources();
    let quick_start = section(README, "## Quick start");
    assert!(!quick_start.contains("architect"));
    for command in [
        "ael setup",
        "ael hook install",
        "ael vet",
        "ael check",
        "ael serve",
    ] {
        assert!(quick_start.contains(command), "missing `{command}`");
    }
    run(&repo, QUICK_START_SETUP, 0);
    repo.spec("system.k", QUICK_START_SYSTEM_K);
    run(&repo, QUICK_START_COMMIT, 0);
    repo
}

fn run(repo: &TestRepo, command: &str, expected: i32) -> String {
    let (output, status) = printed(repo.root(), &format!("{command} </dev/null"));
    assert_eq!(status, expected, "{command}\n{output}");
    output
}

fn assert_pin_needed(output: &str) {
    let findings: Vec<_> = output
        .lines()
        .filter(|line| line.trim_start().starts_with('['))
        .collect();
    assert_eq!(findings.len(), 1, "expected one finding:\n{output}");
    assert!(findings[0].contains("pin/needs-update"), "{}", findings[0]);
}

const WEAKENED_TEST: &str =
    "import { append } from \"./wal\";\n\ntest(\"append keeps order\", () => {});\n";
const CHECK: &str = "ael check";
const ALLOW_CHECK: &str = "ael check --allow-spec-edit";
const STRICT_CHECK: &str = "ael check --strict";
const ALLOW_STRICT_CHECK: &str = "ael check --allow-spec-edit --strict";
const ACCEPT_SPEC: &str = "git -c ael.allowSpecEdit=true commit -qam 'Edit the spec'";
const ACCEPT_PIN: &str = "git -c ael.allowSpecEdit=true commit -qam 'Pin the edited test'";
#[test]
fn quick_start_behaviors_remain_documented_and_pinned() {
    let repo = repo_after_quick_start();
    run(&repo, STRICT_CHECK, 0);
    let status = repo.git(&["status", "--porcelain", "--", ".ael"]);
    assert!(status.stdout.is_empty());
    let (hooks, _) = printed(repo.root(), "ael hook status");
    for installed in ["Claude Code: installed", "Git pre-commit: installed"] {
        assert!(hooks.contains(installed), "{hooks}");
    }
    let repo = repo_after_quick_start();
    repo.spec(
        "system.k",
        &format!("{QUICK_START_SYSTEM_K}\n# An unreviewed edit.\n"),
    );
    run(&repo, CHECK, 3);
    run(&repo, ALLOW_CHECK, 0);
    run(&repo, "git commit -qam 'Edit the spec'", 1);
    run(&repo, ACCEPT_SPEC, 0);

    let repo = repo_with_committed_sources();
    run(&repo, "ael init", 0);
    repo.spec("system.k", QUICK_START_SYSTEM_K);
    run(&repo, CHECK, 0);
    assert_pin_needed(&run(&repo, STRICT_CHECK, 1));
    run(&repo, "ael pin && ael check --strict", 0);

    let repo = repo_after_quick_start();
    repo.write(
        "src/http/routes.test.ts",
        "test(\"handles a body\", () => {});\n",
    );
    let code = r#"code = [impl.Glob("src/http/**")]"#;
    let verifiers = r#"verifiers = [impl.File("src/http/routes.test.ts")]"#;
    repo.spec(
        "system.k",
        &QUICK_START_SYSTEM_K.replace(code, &format!("{code}, {verifiers}")),
    );
    assert!(run(&repo, ALLOW_STRICT_CHECK, 1).contains("pin/needs-update"));
    run(&repo, "ael pin", 0);
    run(&repo, ALLOW_STRICT_CHECK, 0);
}

#[test]
fn workflow_guide_and_source_changes_require_updated_pins() {
    let repo = repo_after_quick_start();
    repo.write("src/storage/wal.test.ts", WEAKENED_TEST);
    assert_eq!(assert_example(&repo, WORKFLOW_GUIDE), (0, 1));
    let repo = repo_after_quick_start();
    repo.write("src/storage/wal.test.ts", WEAKENED_TEST);
    for (command, code) in [
        (CHECK, 1),
        (ALLOW_CHECK, 1),
        ("ael pin", 0),
        (CHECK, 3),
        (ALLOW_CHECK, 0),
        (ACCEPT_PIN, 0),
        (CHECK, 0),
    ] {
        run(&repo, command, code);
    }

    let repo = repo_after_quick_start();
    let changed = "export function append(entry: string, sync = false): void {}\n";
    repo.write("src/storage/wal.ts", changed);
    run(&repo, CHECK, 1);
    run(&repo, ALLOW_CHECK, 1);
    run(&repo, "ael pin && ael check --allow-spec-edit", 0);
}

fn repo_upgrading_past_a_renamed_field() -> (TestRepo, String) {
    let mut repo = repo_with_committed_sources();
    run(&repo, "ael init", 0);
    repo.spec("system.k", QUICK_START_SYSTEM_K);
    run(&repo, "ael pin", 0);
    let obsolete = QUICK_START_SYSTEM_K.replace("verifiers =", "verified_with =");
    repo.spec("system.k", &obsolete);
    let old = repo.commit("add a spec in the old spelling");
    repo.spec("system.k", QUICK_START_SYSTEM_K);
    (repo, old)
}

#[test]
fn base_and_change_examples_require_compilable_specs() {
    let (repo, _) = repo_upgrading_past_a_renamed_field();
    let refused = run(&repo, "ael diff --base HEAD", 1);
    assert!(refused.contains("refusing to diff: base revision"));
    assert!(refused.contains("verified_with"));
    run(&repo, "ael check --allow-spec-edit --strict --base HEAD", 0);
    let (mut repo, old) = repo_upgrading_past_a_renamed_field();
    let change = |base: &str| {
        format!(
            "import ael.change\nimport ael.ref\n\nchange.Change(\"retire_append\") {{\n    title = \"Retire append\"\n    statement = \"Move callers off append.\"\n    rationale = \"A batch call replaces it.\"\n    base = \"{base}\"\n    deprecates = [ref.Operation(\"append\")]\n}}\n"
        )
    };
    let check = format!("ael check --allow-spec-edit --strict --base {old}");
    repo.spec("changes/retire_append.k", &change(&old));
    assert!(run(&repo, &check, 1).contains("which failed to compile"));
    let upgraded = repo.commit("upgrade the spec");
    repo.spec("changes/retire_append.k", &change(&upgraded));
    run(&repo, &check, 0);
}

#[test]
fn handbook_ledger_walkthrough() {
    let repo = initialized_repo(&[
        ("src/ledger/posting.rs", "pub struct Ledger;\n"),
        ("src/accounts/balance.rs", "pub fn read_balance() {}\n"),
        ("src/api/http.rs", "pub fn put_entry() {}\n"),
        (
            "tests/settlement.rs",
            "#[test]\nfn rejects_unbalanced_entry() {}\n",
        ),
    ]);
    let run = |command: &str| run(&repo, command, 0);
    let mut scripts = Vec::new();
    for topic in ["onboarding", "authoring"] {
        for block in fenced_blocks(&run(&format!("ael doc {topic}"))) {
            match block.lang {
                "kcl" => {
                    repo.write(block.title.expect("named KCL file"), &block.body);
                }
                "sh" => scripts.push(block.body),
                lang => panic!("untested {lang} example"),
            }
        }
    }
    run("ael pin && ael check --strict");
    let output = scripts.iter().map(|script| run(script)).collect::<String>();
    for fact in [
        "## Declared unverified gaps (1)",
        "## Absences (1)",
        "ledger → accounts",
        "# Matches: journal write entry",
        "# Edit contract",
        "# Operation `operation.post_entry` — Post entry",
        "JournalIoError",
        "assumption.fsync_persists_to_media",
    ] {
        assert!(output.contains(fact), "missing {fact} in {output}");
    }
}
