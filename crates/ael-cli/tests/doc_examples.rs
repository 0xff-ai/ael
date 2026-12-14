//! Pins the examples in `README.md` and in the workflow guide to the binary, and the behaviour
//! that the README and the guides promise about the spec and the lock.
//!
//! How an example is read:
//! - A fenced block is a file when it names a path, either with `title="<path>"` on the fence or
//!   in the prose line just above it, which then ends with the path in backticks and a colon.
//! - A `console` block lists `$ ` commands. Each is followed by everything the command prints.
//!   `$ echo $?` is followed by the exit status of the command before it.
//! - A `text` block whose title is a command holds an excerpt of what that command prints.
//! - An `sh` block is a script.
//!
//! Blocks take effect in document order, so a file shown after a command is written after it runs.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Output};

use ael_testkit::TestRepo;

const README: &str = include_str!("../../../README.md");
const WORKFLOW_GUIDE: &str = include_str!("../../../handbook/workflow.md");

struct Block {
    lang: String,
    title: Option<String>,
    /// The path in backticks that ends the prose line above the fence, when that line ends `:`.
    named_above: Option<String>,
    body: String,
}

impl Block {
    fn is_output(&self) -> bool {
        matches!(self.lang.as_str(), "console" | "text" | "sh")
    }

    fn file_path(&self) -> Option<&str> {
        if self.is_output() {
            return None;
        }
        self.title.as_deref().or(self.named_above.as_deref())
    }
}

/// The lines from `heading` to the next `## ` heading. A `## ` line inside a fence is output.
fn section(markdown: &str, heading: &str) -> String {
    let mut lines = markdown.lines().skip_while(|line| *line != heading);
    assert!(lines.next().is_some(), "no `{heading}` heading");
    let mut in_fence = false;
    let mut section = String::new();
    for line in lines {
        if line.starts_with("```") {
            in_fence = !in_fence;
        } else if !in_fence && line.starts_with("## ") {
            break;
        }
        section.push_str(line);
        section.push('\n');
    }
    section
}

/// Extract a backticked repo-relative path from the prose line above a fence,
/// preferring a path right before `:` and otherwise matching a backticked path with `/`.
fn path_named_above(prose: &str) -> Option<String> {
    if let Some(path) = prose
        .strip_suffix("`:")
        .and_then(|rest| rest.rsplit_once('`'))
        .map(|(_, path)| path)
    {
        return Some(path.to_owned());
    }
    let mut rest = prose;
    while let Some((_, after_open)) = rest.split_once('`') {
        let Some((span, after_close)) = after_open.split_once('`') else {
            break;
        };
        if span.contains('/') && !span.contains(' ') {
            return Some(span.to_owned());
        }
        rest = after_close;
    }
    None
}

fn fenced_blocks(markdown: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut open: Option<Block> = None;
    let mut last_prose = "";
    for line in markdown.lines() {
        match open.as_mut() {
            Some(_) if line == "```" => blocks.extend(open.take()),
            Some(block) => {
                block.body.push_str(line);
                block.body.push('\n');
            }
            None => {
                if let Some(info) = line.strip_prefix("```") {
                    open = Some(Block {
                        lang: info.split(' ').next().unwrap_or_default().to_owned(),
                        title: info
                            .split_once("title=\"")
                            .and_then(|(_, rest)| rest.split_once('"'))
                            .map(|(title, _)| title.to_owned()),
                        named_above: path_named_above(last_prose),
                        body: String::new(),
                    });
                } else if !line.trim().is_empty() {
                    last_prose = line;
                }
            }
        }
    }
    assert!(open.is_none(), "unclosed fence");
    blocks
}

/// Run `command` through `sh` with this build's `ael` first on `PATH`.
fn sh(root: &Path, command: &str) -> Output {
    let bin = root.join(".git/doc-example-bin");
    if !bin.join("ael").exists() {
        fs::create_dir_all(&bin).expect("create bin dir");
        symlink(env!("CARGO_BIN_EXE_ael"), bin.join("ael")).expect("link ael");
    }
    let path = std::env::var("PATH").expect("PATH");
    Command::new("sh")
        .args(["-ec", command])
        .current_dir(root)
        .env("PATH", format!("{}:{path}", bin.display()))
        .env("AEL_NO_DAEMON", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Example")
        .env("GIT_AUTHOR_EMAIL", "example@example.com")
        .env("GIT_COMMITTER_NAME", "Example")
        .env("GIT_COMMITTER_EMAIL", "example@example.com")
        .env_remove("AEL_BASE")
        .output()
        .expect("spawn sh")
}

/// Standard output and standard error of `command`, interleaved as a terminal shows them.
fn printed(root: &Path, command: &str) -> (String, i32) {
    let output = sh(root, &format!("{{ {command}\n}} 2>&1"));
    (
        String::from_utf8(output.stdout).expect("utf8 output"),
        output.status.code().expect("exit status"),
    )
}

fn trimmed(text: &str) -> String {
    text.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// Run every command of a `console` block and compare what each prints with the block.
fn assert_console(root: &Path, block: &Block) -> usize {
    let mut commands = Vec::new();
    for line in block.body.lines() {
        match line.strip_prefix("$ ") {
            Some(command) => commands.push((command, String::new())),
            None => {
                let (_, shown) = commands
                    .last_mut()
                    .expect("a console block starts with `$ `");
                shown.push_str(line);
                shown.push('\n');
            }
        }
    }
    let mut last_status: Option<i32> = None;
    for (command, shown) in &commands {
        if *command == "echo $?" {
            let status = last_status.expect("`echo $?` follows a command");
            assert_eq!(trimmed(shown), status.to_string(), "exit status shown");
            continue;
        }
        let (actual, status) = printed(root, command);
        assert_eq!(
            trimmed(&actual),
            trimmed(shown),
            "`{command}` no longer prints what the document shows"
        );
        last_status = Some(status);
    }
    commands.len()
}

/// Write an example's files and run its commands, in document order. Returns how many files and
/// commands the example held.
fn assert_example(root: &Path, markdown: &str) -> (usize, usize) {
    let (mut files, mut commands) = (0, 0);
    for block in fenced_blocks(markdown) {
        if let Some(path) = block.file_path() {
            let file = root.join(path);
            fs::create_dir_all(file.parent().expect("file has a parent")).expect("create dirs");
            fs::write(file, &block.body).expect("write example file");
            files += 1;
        } else if block.lang == "console" {
            commands += assert_console(root, &block);
        } else if let Some(command) = block.title.as_deref().filter(|_| block.lang == "text") {
            let (actual, _) = printed(root, command);
            assert!(
                trimmed(&actual).contains(&trimmed(&block.body)),
                "`{command}` no longer prints the excerpt the document shows:\n{actual}"
            );
            commands += 1;
        }
    }
    (files, commands)
}

/// A repository with an empty `.ael/`, as `ael init` leaves it, and the given source files.
fn initialized_repo(sources: &[(&str, &str)]) -> TestRepo {
    let repo = TestRepo::new();
    for (path, content) in sources {
        repo.write(path, content);
    }
    let init = sh(repo.root(), "ael init");
    assert!(init.status.success(), "{init:?}");
    repo
}

#[test]
fn readme_example_prints_what_the_readme_shows() {
    // The Redis example edits `src/ae.c` to include `connection.h` from `component.networking`.
    let repo = initialized_repo(&[
        ("src/ae.c", "int aeProcessEvents(void) { return 0; }\n"),
        ("src/connection.h", "void connClose(void);\n"),
        (
            "src/networking.c",
            "#include \"connection.h\"\nvoid connClose(void) {}\n",
        ),
    ]);
    let (files, commands) = assert_example(repo.root(), &section(README, "## Example"));
    assert_eq!(files, 2, "the spec and the edited source file");
    assert_eq!(commands, 3, "the check, its exit status, and the contract");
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

fn repo_with_committed_sources() -> TestRepo {
    let mut repo = TestRepo::new();
    for (path, content) in QUICK_START_SOURCES {
        repo.write(path, content);
    }
    repo.commit("add sources");
    repo
}

const QUICK_START_SYSTEM_K: &str = r#"import ael
import ael.impl
import ael.ref

ael.Component("http") {
    title = "HTTP"
    statement = "HTTP request handling."
    uses = [ref.component("storage")]
}

ael.Component("storage") {
    title = "Storage"
    statement = "Write-ahead log storage."
    forbids = [ref.component("http")]
}

ael.Operation(ref.component("storage"), "append") {
    title = "Append"
    statement = "Append an entry to the WAL."
}

impl.Bind(ref.component("http")) {
    owns = [impl.glob("src/http/**")]
}

impl.Bind(ref.component("storage")) {
    owns = [impl.glob("src/storage/**")]
}

impl.Bind(ref.component("storage").operation("append")) {
    code = [impl.symbol("append", file="src/storage/wal.ts")]
    verified_by = [impl.file("src/storage/wal.test.ts")]
}
"#;

fn run_quick_start(repo: &TestRepo) {
    let quick_start = section(README, "## Quick start");
    assert!(
        !quick_start.contains("architect"),
        "no step declares a role"
    );
    for expected in [
        "ael setup",
        "ael hook install",
        "ael vet",
        "ael check",
        "ael serve",
    ] {
        assert!(
            quick_start.contains(expected),
            "quick start should document `{expected}`"
        );
    }
    let (setup_out, setup_status) = printed(
        repo.root(),
        "ael setup --non-interactive --mode agent --skills all && ael hook install all",
    );
    assert_eq!(setup_status, 0, "quick start setup failed:\n{setup_out}");
    repo.write(".ael/system.k", QUICK_START_SYSTEM_K);
    let (out, status) = printed(
        repo.root(),
        "ael vet && ael lock && ael check --strict && git add .ael && git commit -m 'Add AEL spec'",
    );
    assert_eq!(status, 0, "quick start vet/lock/commit failed:\n{out}");
}

#[test]
fn readme_quick_start_runs_top_to_bottom() {
    let repo = repo_with_committed_sources();
    run_quick_start(&repo);

    let (strict, status) = printed(repo.root(), "ael check --strict");
    assert_eq!(status, 0, "{strict}");
    let committed = repo.git(&["status", "--porcelain", "--", ".ael"]);
    assert!(committed.stdout.is_empty(), "the script commits `.ael/`");
    let (hooks, _) = printed(repo.root(), "ael hook status");
    for installed in ["Claude Code: installed", "Git pre-commit: installed"] {
        assert!(hooks.contains(installed), "{hooks}");
    }
}

/// A repository where the quick start has run: a committed, locked spec and installed hooks.
fn repo_after_the_quick_start() -> TestRepo {
    let repo = repo_with_committed_sources();
    run_quick_start(&repo);
    repo
}

/// The exit status of `command`, run without a terminal.
fn status_of(repo: &TestRepo, command: &str) -> i32 {
    printed(repo.root(), &format!("{command} </dev/null")).1
}

const WEAKENED_TEST: &str =
    "import { append } from \"./wal\";\n\ntest(\"append keeps order\", () => {});\n";

#[test]
fn spec_change_after_the_quick_start_needs_acceptance() {
    let repo = repo_after_the_quick_start();

    let spec = repo.path(".ael/system.k");
    let edited = fs::read_to_string(&spec).expect("read spec") + "\n# An unreviewed edit.\n";
    fs::write(&spec, edited).expect("edit spec");

    let (refused, status) = printed(repo.root(), "ael check </dev/null");
    assert_eq!(status, 3, "{refused}");
    let (accepted, status) = printed(repo.root(), "ael check --allow-spec-edit </dev/null");
    assert_eq!(status, 0, "{accepted}");

    let commit = "commit -qam 'Edit the spec' </dev/null";
    let (refused, status) = printed(repo.root(), &format!("git {commit}"));
    assert_ne!(status, 0, "{refused}");
    let (accepted, status) = printed(
        repo.root(),
        &format!("git -c ael.allowSpecEdit=true {commit}"),
    );
    assert_eq!(status, 0, "{accepted}");
}

#[test]
fn a_needs_lock_warning_fails_a_strict_check_until_the_lock_is_written() {
    let repo = repo_with_committed_sources();
    let (output, status) = printed(repo.root(), "ael init");
    assert_eq!(status, 0, "{output}");
    repo.write(".ael/system.k", QUICK_START_SYSTEM_K);

    // An authored spec passes a plain check, but strict fails on the missing lock.
    let (plain, status) = printed(repo.root(), "ael check");
    assert_eq!(status, 0, "{plain}");
    let (strict, status) = printed(repo.root(), "ael check --strict");
    assert_eq!(status, 1, "{strict}");
    let findings: Vec<&str> = strict
        .lines()
        .filter(|line| line.trim_start().starts_with('['))
        .collect();
    let [finding] = findings.as_slice() else {
        panic!("expected one finding:\n{strict}")
    };
    assert!(finding.contains("lock/needs-update"), "{finding}");
    let (locked, status) = printed(repo.root(), "ael lock && ael check --strict");
    assert_eq!(status, 0, "{locked}");

    // A newly bound verifier is the same contract on a locked corpus.
    let repo = repo_after_the_quick_start();
    repo.write(
        "src/http/routes.test.ts",
        "test(\"handles a body\", () => {});\n",
    );
    let spec = repo.path(".ael/system.k");
    let bound = fs::read_to_string(&spec).expect("read spec")
        + "\nimpl.Bind(ref.component(\"http\")) {\n    verified_by = [impl.file(\"src/http/routes.test.ts\")]\n}\n";
    fs::write(&spec, bound).expect("bind the verifier");
    let (strict, status) = printed(
        repo.root(),
        "ael check --allow-spec-edit --strict </dev/null",
    );
    assert_eq!(status, 1, "{strict}");
    assert!(strict.contains("lock/needs-update"), "{strict}");
    assert_eq!(status_of(&repo, "ael lock"), 0);
    assert_eq!(status_of(&repo, "ael check --allow-spec-edit --strict"), 0);
}

#[test]
fn workflow_guide_shows_what_ael_lock_prints_after_a_verifier_edit() {
    let repo = repo_after_the_quick_start();
    repo.write("src/storage/wal.test.ts", WEAKENED_TEST);

    let (files, commands) = assert_example(repo.root(), &section(WORKFLOW_GUIDE, "## Locking"));
    assert_eq!(
        (files, commands),
        (0, 1),
        "the section shows one `ael lock`"
    );
}

#[test]
fn weakened_locked_test_fails_until_its_new_lock_is_accepted() {
    let repo = repo_after_the_quick_start();
    repo.write("src/storage/wal.test.ts", WEAKENED_TEST);
    assert_eq!(status_of(&repo, "ael check"), 1);
    assert_eq!(
        status_of(&repo, "ael check --allow-spec-edit"),
        1,
        "`--allow-spec-edit` accepts no drift"
    );

    assert_eq!(status_of(&repo, "ael lock"), 0);
    assert_eq!(
        status_of(&repo, "ael check"),
        3,
        "the new lock is a spec change"
    );
    assert_eq!(status_of(&repo, "ael check --allow-spec-edit"), 0);

    let commit = "git -c ael.allowSpecEdit=true commit -qam 'Lock the edited test'";
    assert_eq!(status_of(&repo, commit), 0);
    assert_eq!(status_of(&repo, "ael check"), 0);
}

#[test]
fn changed_signature_of_an_anchored_symbol_fails_until_it_is_locked() {
    let repo = repo_after_the_quick_start();
    repo.write(
        "src/storage/wal.ts",
        "export function append(entry: string, sync = false): void {}\n",
    );
    assert_eq!(status_of(&repo, "ael check"), 1);
    assert_eq!(
        status_of(&repo, "ael check --allow-spec-edit"),
        1,
        "`--allow-spec-edit` accepts no drift"
    );

    assert_eq!(status_of(&repo, "ael lock"), 0);
    assert_eq!(status_of(&repo, "ael check --allow-spec-edit"), 0);
}

/// A repository whose `HEAD` spells a spec field in a way this `ael` does not know, as after a
/// rename, and whose working tree spells it correctly. Returns the repository and `HEAD`.
fn repo_upgrading_past_a_renamed_field() -> (TestRepo, String) {
    let mut repo = repo_with_committed_sources();
    let (output, status) = printed(repo.root(), "ael init");
    assert_eq!(status, 0, "{output}");
    repo.write(".ael/system.k", QUICK_START_SYSTEM_K);
    let (output, status) = printed(repo.root(), "ael lock");
    assert_eq!(status, 0, "{output}");

    let spec = repo.path(".ael/system.k");
    let current = fs::read_to_string(&spec).expect("read spec");
    assert!(current.contains("verified_by ="), "{current}");
    fs::write(&spec, current.replace("verified_by =", "verified_with =")).expect("write spec");
    let old = repo.commit("add a spec in the old spelling");
    fs::write(&spec, current).expect("restore spec");
    (repo, old)
}

#[test]
fn diff_refuses_a_base_whose_spec_does_not_compile_and_check_still_runs() {
    let (repo, _) = repo_upgrading_past_a_renamed_field();

    let (refused, status) = printed(repo.root(), "ael diff --base HEAD");
    assert_eq!(status, 70, "{refused}");
    assert!(
        refused.contains("refusing to diff: base revision"),
        "{refused}"
    );
    assert!(refused.contains("verified_with"), "{refused}");

    let (checked, status) = printed(
        repo.root(),
        "ael check --allow-spec-edit --strict --base HEAD </dev/null",
    );
    assert_eq!(status, 0, "{checked}");
}

#[test]
fn change_that_deprecates_needs_a_base_that_compiles() {
    let (mut repo, old) = repo_upgrading_past_a_renamed_field();
    let change = |base: &str| {
        format!(
            "import ael.change\nimport ael.ref\n\nchange.Change(\"retire_append\") {{\n    title = \"Retire append\"\n    statement = \"Move callers off append.\"\n    rationale = \"A batch call replaces it.\"\n    base = \"{base}\"\n    deprecates = [ref.component(\"storage\").operation(\"append\")]\n}}\n"
        )
    };
    let check = format!("ael check --allow-spec-edit --strict --base {old} </dev/null");

    repo.spec("changes/retire_append.k", &change(&old));
    let (refused, status) = printed(repo.root(), &check);
    assert_eq!(status, 1, "{refused}");
    assert!(refused.contains("which failed to compile"), "{refused}");

    let upgraded = repo.commit("upgrade the spec");
    repo.spec("changes/retire_append.k", &change(&upgraded));
    let (checked, status) = printed(repo.root(), &check);
    assert_eq!(status, 0, "{checked}");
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
    let run = |command: &str| {
        let (output, status) = printed(repo.root(), command);
        assert_eq!(status, 0, "{command}\n{output}");
        output
    };
    let mut scripts = Vec::new();
    for topic in ["onboarding", "authoring"] {
        let chapter = run(&format!("ael doc {topic}"));
        for block in fenced_blocks(&chapter) {
            match block.lang.as_str() {
                "kcl" => {
                    repo.write(block.file_path().expect("named KCL file"), &block.body);
                }
                "sh" => scripts.push(block.body),
                lang => panic!("untested {lang} example"),
            }
        }
    }
    run("ael lock && ael check --strict");
    let output: String = scripts.iter().map(|script| run(script)).collect();
    for fact in [
        "# AEL vet",
        "# System map",
        "# Edit contract",
        "# Context",
        "JournalIoError",
        "assumption.fsync_persists_to_media",
    ] {
        assert!(output.contains(fact), "missing {fact} in {output}");
    }
}
