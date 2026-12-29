//! Hook installation, uninstallation, preview, and status inspection for Claude Code, Pi and Git.

use std::collections::BTreeMap;
use std::env;
#[cfg(unix)]
use std::ffi::OsStr;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use ael_engine::GitRev;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::write_output;
use crate::install::{
    Change, ConfigEntry, ConfigFile, FileContents, apply_changes, managed_digest,
};

fn hook_path(bytes: &[u8]) -> Result<PathBuf> {
    #[cfg(unix)]
    return Ok(OsStr::from_bytes(bytes).into());
    #[cfg(windows)]
    Ok(std::str::from_utf8(bytes)?.into())
}

const CLAUDE_SETTINGS: &str = ".claude/settings.json";
const MANAGED_COMMAND: &str = " # ael-managed-hook:";
const GIT_BEGIN: &[u8] = b"# >>> ael-pre-commit >>>";
const GIT_END: &[u8] = b"# <<< ael-pre-commit <<<";
const GIT_SHEBANG: &[u8] = b"#!/usr/bin/env sh\n";
const GIT_SCOPE: &str = "git-pre-commit-index";
const GIT_ORIGINAL: &str = "# ael-original-hook: ";
const GIT_SCRIPT: &str = "# ael-original-script: ";

#[derive(clap::Subcommand)]
pub enum Manage {
    /// Install AEL hooks without replacing unrelated configuration.
    ///
    /// The `git-pre-commit` hook checks the staged snapshot. Protected spec changes need human review.
    Install {
        #[command(flatten)]
        selection: Selection,
        /// AEL executable path for installed hooks.
        #[arg(long, value_name = "PATH")]
        bin: Option<PathBuf>,
        /// Base revision for Claude Code checks.
        #[arg(long, value_name = "REV")]
        base: Option<GitRev>,
    },
    /// Remove AEL-managed hooks.
    Uninstall(Selection),
    /// Show which AEL hooks are installed.
    Status {
        /// Check global agent settings.
        #[arg(long)]
        global: bool,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(clap::Args)]
pub struct Selection {
    #[arg(value_enum)]
    target: Target,
    /// Use global agent settings.
    #[arg(long)]
    global: bool,
    /// Print the plan without writing files.
    #[arg(long)]
    dry_run: bool,
    /// Print JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Target {
    ClaudeCode,
    GitPreCommit,
    Pi,
    /// Claude Code and Git pre-commit only.
    All,
}

pub(super) enum Edit {
    Install { bin: String, base: Option<GitRev> },
    Uninstall,
}

fn warn_if_ael_missing() {
    if !crate::doctor::ael_on_path() {
        eprintln!(
            "warning: AEL hooks invoke `ael` from PATH, but no `ael` executable was \
             found there. Install it globally (`brew install 0xff-ai/tap/ael`, https://ael.sh, or \
             `cargo install --path crates/ael-cli`) or re-run with `--bin <path-to-ael>`."
        );
    }
}

impl Manage {
    pub fn run(self, root: &Path, out: &mut impl Write) -> Result<()> {
        let root = root
            .canonicalize()
            .with_context(|| format!("resolving {}", root.display()))?;
        match self {
            Self::Install {
                selection,
                bin,
                base,
            } => {
                let bare = bin.is_none();
                let dry_run = selection.dry_run;
                let bin = match bin {
                    Some(path) => {
                        if path.as_os_str().is_empty() {
                            return Err(
                                crate::UsageError("--bin must be nonempty".to_owned()).into()
                            );
                        }
                        let path = std::path::absolute(path)?;
                        let path = path.to_str().ok_or_else(|| {
                            crate::UsageError("--bin must be valid UTF-8".to_owned())
                        })?;
                        if path.contains('\n') {
                            return Err(
                                crate::UsageError("--bin must fit on one line".to_owned()).into()
                            );
                        }
                        match selection.target {
                            Target::Pi => path.to_owned(),
                            _ => shell_word(path),
                        }
                    }
                    None => "ael".to_owned(),
                };
                selection.run(&root, &Edit::Install { bin, base }, out)?;
                // Hooks invoke bare `ael` unless `--bin` pinned an absolute path, so a global
                // install on PATH is required. Warn (never fail) instead of leaving the user with
                // hooks that silently never run.
                if bare && !dry_run {
                    warn_if_ael_missing();
                }
                Ok(())
            }
            Self::Uninstall(selection) => selection.run(&root, &Edit::Uninstall, out),
            Self::Status { global, json } => status(&root, global, json, out),
        }
    }
}

impl Selection {
    fn run(self, root: &Path, edit: &Edit, out: &mut impl Write) -> Result<()> {
        let mut changes = Vec::new();
        if matches!(self.target, Target::Pi) {
            if matches!(edit, Edit::Install { base: Some(_), .. }) {
                return Err(crate::UsageError("--base is not supported for pi".to_owned()).into());
            }
            let path = pi_path(root, self.global)?;
            changes.push(plan_pi(agent_file(root, path, self.global)?, edit)?);
        }
        if matches!(self.target, Target::ClaudeCode | Target::All) {
            let path = claude_path(root, self.global)?;
            changes.push(plan_claude(agent_file(root, path, self.global)?, edit)?);
        }
        if matches!(self.target, Target::GitPreCommit | Target::All) {
            match git_hook_path(root)? {
                Some(path) => changes.push(plan_git(path, edit)?),
                None if !matches!(edit, Edit::Uninstall) => {
                    return Err(crate::UsageError(format!(
                        "{} is outside a Git repository",
                        root.display()
                    ))
                    .into());
                }
                None => {}
            }
        }
        if !self.dry_run {
            apply_changes(&changes)?;
        }
        let operation = if matches!(edit, Edit::Install { .. }) {
            "install"
        } else {
            "uninstall"
        };
        if self.json {
            return write_output(
                out,
                Some(json!({
                    "operation": operation,
                    "dry_run": self.dry_run,
                    "changes": changes.iter().map(|plan| json!({
                        "path": plan.file.path.to_string_lossy(),
                        "action": plan.action(),
                    })).collect::<Vec<_>>(),
                })),
            );
        }
        for change in changes {
            change.report(out, self.dry_run)?;
        }
        Ok(())
    }
}

const PI_EXTENSION: &str = include_str!("../../../../npm/pi-ael/ael.ts");
const PI_EXPORT: &str = "export default createAelExtension();";
const PI_HEADER: &str = "// ael-managed-hook: ";

fn pi_path(root: &Path, global: bool) -> Result<PathBuf> {
    let dir = if !global {
        root.join(".pi")
    } else if let Some(dir) = env::var_os("PI_CODING_AGENT_DIR").filter(|dir| !dir.is_empty()) {
        PathBuf::from(dir)
    } else {
        home()?.join(".pi/agent")
    };
    Ok(dir.join("extensions/ael.ts"))
}

fn agent_file(root: &Path, path: PathBuf, global: bool) -> Result<ConfigFile> {
    if global {
        ConfigFile::read(path)
    } else {
        ConfigFile::read_project(root, path, true)
    }
}

fn pi_body(file: &ConfigFile) -> Result<Option<&str>> {
    let Some(contents) = file.contents() else {
        return Ok(None);
    };
    let body = std::str::from_utf8(&contents.bytes)
        .ok()
        .and_then(|text| text.strip_prefix(PI_HEADER))
        .and_then(|text| text.split_once('\n'))
        .filter(|(digest, body)| *digest == managed_digest("pi-extension", body))
        .map(|(_, body)| body)
        .with_context(|| {
            format!(
                "{} is unmanaged or modified. Move it aside before managing the Pi extension.",
                file.path.display()
            )
        })?;
    Ok(Some(body))
}

pub(crate) fn pi_status(root: &Path, global: bool) -> HookStatus {
    HookStatus::read(pi_path(root, global).map(Some), |path, status| {
        let file = agent_file(root, path, global)?;
        let Some(body) = pi_body(&file)? else {
            return Ok(State::Missing);
        };
        status.bare_pi = body.trim_end().ends_with(PI_EXPORT);
        Ok(if body.starts_with(pi_source()) {
            State::Installed
        } else {
            State::Stale
        })
    })
}

fn pi_source() -> &'static str {
    PI_EXTENSION
        .trim_end()
        .strip_suffix(PI_EXPORT)
        .expect("Pi extension ends with the default export")
}

fn plan_pi(file: ConfigFile, edit: &Edit) -> Result<Change> {
    pi_body(&file)?;
    let next = match edit {
        Edit::Install { bin, .. } => {
            let body = if bin == "ael" {
                PI_EXTENSION.to_owned()
            } else {
                format!(
                    "{}export default createAelExtension({{ bin: {} }});\n",
                    pi_source(),
                    json!(bin)
                )
            };
            let digest = managed_digest("pi-extension", &body);
            Some(ConfigEntry::Regular(FileContents {
                bytes: format!("{PI_HEADER}{digest}\n{body}").into_bytes(),
                mode: file.mode(0o644),
            }))
        }
        Edit::Uninstall => None,
    };
    Ok(Change { file, next })
}

fn home() -> Result<PathBuf> {
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .context("HOME is unset")
}

fn claude_path(root: &Path, global: bool) -> Result<PathBuf> {
    if global {
        Ok(home()?.join(CLAUDE_SETTINGS))
    } else {
        Ok(root.join(CLAUDE_SETTINGS))
    }
}

pub(super) fn git_hook_path(root: &Path) -> Result<Option<PathBuf>> {
    let git = |args: &[&str]| {
        Command::new("git")
            .current_dir(root)
            .env("LC_ALL", "C")
            .args(args)
            .output()
            .context("resolving the Git pre-commit hook path")
    };
    let path_from = |output: std::process::Output| {
        ensure!(
            output.status.success(),
            "resolving the Git pre-commit hook path: {}",
            String::from_utf8_lossy(&output.stderr).trim_end()
        );
        let line = output
            .stdout
            .strip_suffix(b"\n")
            .context("missing Git path")?;
        hook_path(line)
    };
    let output = git(&["rev-parse", "--path-format=absolute", "--git-path", "hooks"])?;
    if output.stderr.starts_with(b"fatal: not a git repository") {
        return Ok(None);
    }
    let dir = resolve_hook_directory(&path_from(output)?)?;
    let configured = git(&["config", "--get", "core.hooksPath"])?;
    let allowed = match configured.status.code() {
        Some(0) => path_from(git(&["rev-parse", "--show-toplevel"])?)?,
        Some(1) => path_from(git(&[
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
        ])?)?,
        _ => anyhow::bail!(
            "reading core.hooksPath: {}",
            String::from_utf8_lossy(&configured.stderr).trim_end()
        ),
    };
    // A custom hooks directory can be shared by unrelated repositories.
    if !dir.starts_with(allowed.canonicalize()?) {
        return Err(crate::UsageError(format!(
            "Git hooks directory {} is outside the repository; choose a repository-local core.hooksPath",
            dir.display()
        ))
        .into());
    }
    Ok(Some(dir.join("pre-commit")))
}

fn resolve_hook_directory(path: &Path) -> Result<PathBuf> {
    let dir = crate::install::resolve_state_path(path)
        .with_context(|| format!("resolving {}", path.display()))?;
    if dir.exists() && !dir.is_dir() {
        return Err(crate::UsageError(format!("{} is not a directory", dir.display())).into());
    }
    Ok(dir)
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Installed,
    Partial,
    Missing,
    Stale,
    Invalid,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Installed => "installed",
            Self::Partial => "partial",
            Self::Missing => "missing",
            Self::Stale => "stale",
            Self::Invalid => "invalid configuration",
        }
    }
}

#[derive(Serialize)]
pub(crate) struct HookStatus {
    pub(crate) path: Option<camino::Utf8PathBuf>,
    pub(crate) state: State,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    events: EventStates,
    #[serde(skip)]
    pub(crate) bare_pi: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<String>,
}

impl HookStatus {
    fn read(
        path: Result<Option<PathBuf>>,
        inspect: impl FnOnce(PathBuf, &mut Self) -> Result<State>,
    ) -> Self {
        let mut status = Self {
            path: None,
            state: State::Missing,
            events: BTreeMap::new(),
            bare_pi: false,
            error: None,
        };
        match path.and_then(|path| {
            let Some(path) = path else {
                return Ok(State::Missing);
            };
            status.path = Some(
                camino::Utf8PathBuf::from_path_buf(path.clone()).unwrap_or_else(|p| {
                    camino::Utf8PathBuf::from(p.to_string_lossy().into_owned())
                }),
            );
            inspect(path, &mut status)
        }) {
            Ok(state) => status.state = state,
            Err(err) => {
                status.state = State::Invalid;
                status.error = Some(format!("{err:#}"));
            }
        }
        status
    }

    fn print(&self, out: &mut impl Write, name: &str) -> Result<()> {
        write!(out, "{name}: {}", self.state.label())?;
        if let Some(path) = &self.path {
            write!(out, " ({path})")?;
        }
        writeln!(out)?;
        if let Some(error) = &self.error {
            writeln!(out, "  {error}")?;
        }
        for (event, state) in &self.events {
            writeln!(out, "  {event}: {}", state.label())?;
        }
        Ok(())
    }
}

/// The state of each AEL integration, as `ael hook status` reports it.
#[derive(Serialize)]
pub(crate) struct HookStatuses {
    pub(crate) claude_code: HookStatus,
    pub(crate) git_pre_commit: HookStatus,
    pub(crate) pi: HookStatus,
}

fn status(root: &Path, global: bool, json: bool, out: &mut impl Write) -> Result<()> {
    let statuses = statuses(root, global);
    if json {
        write_output(out, Some(serde_json::to_value(&statuses)?))
    } else {
        statuses.claude_code.print(out, "Claude Code")?;
        statuses.pi.print(out, "Pi")?;
        statuses.git_pre_commit.print(out, "Git pre-commit")
    }
}

/// Read every integration's state under the canonical `root`.
pub(crate) fn statuses(root: &Path, global: bool) -> HookStatuses {
    let claude_code = HookStatus::read(claude_path(root, global).map(Some), |path, status| {
        let file = ConfigFile::read(path)?;
        status.events = claude_events(&mut file.json()?, None)?;
        Ok(
            if status
                .events
                .values()
                .all(|state| *state == State::Installed)
            {
                State::Installed
            } else if status.events.values().all(|state| *state == State::Missing) {
                State::Missing
            } else if status.events.values().any(|state| *state == State::Stale) {
                State::Stale
            } else {
                State::Partial
            },
        )
    });
    let git_pre_commit = HookStatus::read(git_hook_path(root), |path, _| {
        git_state(&ConfigFile::read_verified_hook(path)?)
    });
    HookStatuses {
        claude_code,
        git_pre_commit,
        pi: pi_status(root, global),
    }
}

type Object = serde_json::Map<String, Value>;
type EventStates = BTreeMap<&'static str, State>;

fn shell_word(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

fn mark_command(body: &str, scope: &str) -> String {
    // A shell comment identifies ownership even when the command is edited. The digest lets
    // status detect drift without resolving the user's binary or guessing their base revision.
    format!("{body}{MANAGED_COMMAND}{}", managed_digest(scope, body))
}

fn valid_command(command: &str, scope: &str) -> bool {
    command
        .rsplit_once(MANAGED_COMMAND)
        .is_some_and(|(body, _)| mark_command(body, scope) == command)
}

fn owned_command(action: &Value) -> Option<&str> {
    let command = action.get("command")?.as_str()?;
    let (_, digest) = command.rsplit_once(MANAGED_COMMAND)?;
    (digest.len() == 16 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(command)
}

struct Event {
    name: &'static str,
    arg: &'static str,
    matcher: Option<&'static str>,
}

const EVENTS: [Event; 3] = [
    Event {
        name: "SessionStart",
        arg: "session-start",
        matcher: None,
    },
    Event {
        name: "PostToolUse",
        arg: "post-tool-use",
        matcher: Some("Edit|Write|MultiEdit"),
    },
    Event {
        name: "Stop",
        arg: "stop",
        matcher: None,
    },
];

impl Event {
    fn registration(&self, bin: &str, base: Option<&GitRev>) -> Value {
        let mut command = format!("{bin} hook claude-code {}", self.arg);
        if let Some(base) = base {
            command.push_str(" --base ");
            command.push_str(&shell_word(base.as_str()));
        }
        let mut group = json!({
            "hooks": [{"type": "command", "command": mark_command(&command, self.name)}]
        });
        if let Some(matcher) = self.matcher {
            group["matcher"] = json!(matcher);
        }
        group
    }

    fn state(&self, groups: &[Value]) -> Result<State> {
        let mut state = State::Missing;
        for group in groups {
            let actions = group
                .get("hooks")
                .and_then(Value::as_array)
                .with_context(|| {
                    format!("hooks.{} entries must contain a hooks array", self.name)
                })?;
            let matcher = self.matcher.map(Value::from);
            for (action, command) in actions
                .iter()
                .filter_map(|action| Some((action, owned_command(action)?)))
            {
                state = if state == State::Missing
                    && group.get("matcher") == matcher.as_ref()
                    && action.as_object().is_some_and(|fields| fields.len() == 2)
                    && action["type"] == "command"
                    && valid_command(command, self.name)
                {
                    State::Installed
                } else {
                    State::Stale
                };
            }
        }
        Ok(state)
    }
}

fn object_field<'a>(
    doc: &'a mut Object,
    name: &str,
    create: bool,
) -> Result<Option<&'a mut Object>> {
    if create {
        doc.entry(name)
            .or_insert_with(|| Value::Object(Object::new()));
    }
    doc.get_mut(name)
        .map(|field| {
            field
                .as_object_mut()
                .with_context(|| format!("{name} must be an object"))
        })
        .transpose()
}

fn claude_events(doc: &mut Object, edit: Option<&Edit>) -> Result<EventStates> {
    let install = matches!(edit, Some(Edit::Install { .. }));
    let mut empty = Object::new();
    let hooks = object_field(doc, "hooks", install)?.unwrap_or(&mut empty);
    let had_hooks = !hooks.is_empty();
    let mut states = BTreeMap::new();
    for event in EVENTS {
        if install {
            hooks
                .entry(event.name)
                .or_insert_with(|| Value::Array(Vec::new()));
        }
        let Some(groups) = hooks.get_mut(event.name) else {
            states.insert(event.name, State::Missing);
            continue;
        };
        let groups = groups
            .as_array_mut()
            .with_context(|| format!("hooks.{} must be an array", event.name))?;
        let state = event.state(groups)?;
        states.insert(event.name, state);
        if let Some(edit) = edit {
            let registration = match edit {
                Edit::Install { bin, base } => Some(event.registration(bin, base.as_ref())),
                Edit::Uninstall => None,
            };
            if state == State::Installed
                && registration
                    .as_ref()
                    .is_some_and(|value| groups.contains(value))
            {
                continue;
            }
            groups.retain_mut(|group| {
                let fields = group
                    .as_object_mut()
                    .expect("group validated by Event::state");
                let contains_other_fields =
                    fields.keys().any(|key| key != "hooks" && key != "matcher");
                let actions = fields
                    .get_mut("hooks")
                    .and_then(Value::as_array_mut)
                    .expect("group has a hooks array");
                let was_empty = actions.is_empty();
                actions.retain(|action| owned_command(action).is_none());
                was_empty || !actions.is_empty() || contains_other_fields
            });
            if let Some(registration) = registration {
                groups.push(registration);
            } else if state != State::Missing && groups.is_empty() {
                hooks.remove(event.name);
            }
        }
    }
    if had_hooks && hooks.is_empty() {
        doc.remove("hooks");
    }
    Ok(states)
}

struct GitBlock<'a> {
    offset: usize,
    body: &'a [u8],
}

impl GitBlock<'_> {
    fn metadata(&self, prefix: &str) -> Option<&[u8]> {
        self.body
            .split(|byte| *byte == b'\n')
            .next()?
            .strip_prefix(prefix.as_bytes())
    }

    fn command(&self) -> Option<&str> {
        std::str::from_utf8(self.body.strip_suffix(b"\n")?).ok()
    }

    fn valid(&self) -> bool {
        self.command()
            .is_some_and(|command| valid_command(command, GIT_SCOPE))
    }
}

fn strip_git_blocks(script: &[u8]) -> Result<(Vec<u8>, Vec<GitBlock<'_>>)> {
    let mut plain = Vec::new();
    let mut blocks = Vec::new();
    let mut start = None;
    let mut offset = 0;
    for line in script.split_inclusive(|byte| *byte == b'\n') {
        match line.strip_suffix(b"\n").unwrap_or(line) {
            GIT_BEGIN => {
                ensure!(start.is_none(), "nested AEL pre-commit block");
                start = Some(offset + line.len());
            }
            GIT_END => {
                let start = start
                    .take()
                    .context("unmatched AEL pre-commit end marker")?;
                blocks.push(GitBlock {
                    offset: plain.len(),
                    body: &script[start..offset],
                });
            }
            _ if start.is_none() => plain.extend_from_slice(line),
            _ => {}
        }
        offset += line.len();
    }
    ensure!(start.is_none(), "unclosed AEL pre-commit block");
    Ok((plain, blocks))
}

fn git_state(file: &ConfigFile) -> Result<State> {
    let Some(contents) = file.contents() else {
        return Ok(State::Missing);
    };
    let (script, blocks) = strip_git_blocks(&contents.bytes)?;
    Ok(match blocks.as_slice() {
        [] => State::Missing,
        [block]
            if contents.mode & 0o100 != 0
                && block.offset == script.len()
                && block.valid()
                && (script == GIT_SHEBANG || original_git_script(&script, &blocks)?.is_some()) =>
        {
            State::Installed
        }
        _ => State::Stale,
    })
}

pub(super) fn plan_git(path: PathBuf, edit: &Edit) -> Result<Change> {
    let file = ConfigFile::read_verified_hook(path)?;
    let next = (|| -> Result<Option<ConfigEntry>> {
        let (script, blocks) = match file.contents() {
            Some(contents) => strip_git_blocks(&contents.bytes)?,
            None => (GIT_SHEBANG.to_vec(), Vec::new()),
        };
        let original = match &file.entry {
            Some(ConfigEntry::Link(target)) => Some(target.clone()),
            _ => original_git_link(&script, &blocks)?,
        };
        let script = original_git_script(&script, &blocks)?.unwrap_or(&script);
        match edit {
            Edit::Install { bin, .. } => {
                let mut bytes = GIT_SHEBANG.to_vec();
                let mut metadata = String::new();
                if original.is_none() && script != GIT_SHEBANG {
                    let mut delimiter = String::from("AEL_ORIGINAL_HOOK");
                    while script
                        .split(|byte| *byte == b'\n')
                        .any(|line| line == delimiter.as_bytes())
                    {
                        delimiter.push('_');
                    }
                    let (prefix, suffix) = git_script_wrapper(script.len(), &delimiter);
                    bytes.extend_from_slice(prefix.as_bytes());
                    bytes.extend_from_slice(script);
                    bytes.extend_from_slice(suffix.as_bytes());
                    metadata = format!("{GIT_SCRIPT}{} {delimiter}\n", script.len());
                }
                let body = git_hook_command(bin, &file.path, original.as_deref(), metadata)?;
                bytes.extend_from_slice(GIT_BEGIN);
                writeln!(bytes, "\n{body}")?;
                bytes.extend_from_slice(GIT_END);
                bytes.push(b'\n');
                Ok(Some(ConfigEntry::Regular(FileContents {
                    bytes,
                    mode: file.mode(0o644) | 0o111,
                })))
            }
            Edit::Uninstall if blocks.is_empty() => Ok(file.entry.clone()),
            Edit::Uninstall => Ok(Some(original.map_or_else(
                || {
                    ConfigEntry::Regular(FileContents {
                        bytes: script.to_vec(),
                        mode: file.mode(0o644),
                    })
                },
                ConfigEntry::Link,
            ))),
        }
    })()
    .with_context(|| format!("planning {}", file.path.display()))?;
    Ok(Change { file, next })
}

fn original_git_link(script: &[u8], blocks: &[GitBlock<'_>]) -> Result<Option<PathBuf>> {
    for block in blocks {
        let Some(target) = block.metadata(GIT_ORIGINAL) else {
            continue;
        };
        ensure!(
            script == GIT_SHEBANG
                && blocks.len() == 1
                && block.offset == script.len()
                && block.valid(),
            "managed pre-commit wrapper has been edited"
        );
        let target: Vec<u8> = serde_json::from_slice(target)?;
        return Ok(Some(hook_path(&target)?));
    }
    Ok(None)
}

fn original_git_script<'a>(script: &'a [u8], blocks: &[GitBlock<'_>]) -> Result<Option<&'a [u8]>> {
    for block in blocks {
        let Some(metadata) = block.metadata(GIT_SCRIPT) else {
            continue;
        };
        ensure!(
            blocks.len() == 1 && block.offset == script.len() && block.valid(),
            "managed pre-commit wrapper has been edited"
        );
        let (size, delimiter) = std::str::from_utf8(metadata)?
            .split_once(' ')
            .context("invalid original pre-commit script metadata")?;
        let size = size.parse()?;
        let (prefix, suffix) = git_script_wrapper(size, delimiter);
        let original = script
            .strip_prefix(GIT_SHEBANG)
            .and_then(|script| script.strip_prefix(prefix.as_bytes()))
            .and_then(|script| script.strip_suffix(suffix.as_bytes()))
            .filter(|script| script.len() == size)
            .context("managed pre-commit wrapper has been edited")?;
        return Ok(Some(original));
    }
    Ok(None)
}

fn git_script_wrapper(size: usize, delimiter: &str) -> (String, String) {
    // Execute the user hook with its own interpreter, options, and original hook basename.
    let prefix = format!(
        r#"(
    set -e
    user_dir=$(mktemp -d "$(dirname "$0")/.ael-pre-commit.XXXXXXXX")
    trap 'rm -rf "$user_dir"' EXIT
    trap 'exit 1' HUP INT TERM
    user_hook="$user_dir/$(basename "$0")"
    head -c {size} > "$user_hook" <<'{delimiter}'
"#
    );
    let suffix = format!(
        r#"
{delimiter}
    chmod u+x "$user_hook"
    "$user_hook" "$@"
)
ael_user_status=$?
[ "$ael_user_status" -eq 0 ] || exit "$ael_user_status"
"#
    );
    (prefix, suffix)
}

fn git_hook_command(
    bin: &str,
    hook: &Path,
    original: Option<&Path>,
    mut body: String,
) -> Result<String> {
    use std::fmt::Write as _;

    if let Some(target) = original {
        let saved = serde_json::to_string(target.as_os_str().as_encoded_bytes())?;
        writeln!(body, "{GIT_ORIGINAL}{saved}")?;
        let resolved = hook.parent().expect("hook has a parent").join(target);
        // Shell octal escapes preserve non-UTF-8 paths, and the sentinel preserves trailing newlines.
        body.push_str("orig=$(printf '%b' '");
        for byte in resolved.as_os_str().as_encoded_bytes() {
            write!(body, "\\0{byte:03o}")?;
        }
        body.push_str("x') || exit $?\norig=${orig%?}\n\"$orig\" \"$@\" || exit $?\n");
    }
    // The engine discovers Git metadata on disk. Give it a private index and HEAD while
    // keeping the source repository's objects and refs available for baseline comparisons.
    write!(
        body,
        r#"(
    set -e
    git_env=$(git rev-parse --local-env-vars)
    # `git -c ael.allowSpecEdit=true commit` accepts a `.ael/` change; read it before `unset`.
    allow_spec_edit=$(git config --type=bool --get ael.allowSpecEdit || true)
    checkout=$(git rev-parse --show-toplevel)
    common=$(git rev-parse --path-format=absolute --git-common-dir)
    objects=$(git rev-parse --path-format=absolute --git-path objects)
    index=$(git rev-parse --path-format=absolute --git-path index)
    format=$(git rev-parse --show-object-format)
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' HUP INT TERM
    snapshot=$(cd "$tmp" && pwd -P)/worktree
    if [ -f "$index" ]; then
        cp "$index" "$tmp/index"
    fi
    tree=$(GIT_INDEX_FILE="$tmp/index" git write-tree)
    if ! head=$(git rev-parse --verify --quiet HEAD); then
        head="ref: $(git symbolic-ref HEAD)"
    fi
    unset $git_env
    git init --quiet --template= --object-format="$format" "$snapshot"
    mkdir -p "$snapshot/.git/info"
    printf '%s\n' '* -text -eol -filter -ident -working-tree-encoding -crlf' > "$snapshot/.git/info/attributes"
    GIT_OBJECT_DIRECTORY="$objects" git -C "$snapshot" read-tree "$tree"
    GIT_OBJECT_DIRECTORY="$objects" git -C "$snapshot" -c core.symlinks=true \
        checkout-index --all --prefix="$snapshot/"
    printf '%s\n' "$common" > "$snapshot/.git/commondir"
    printf '%s\n' "$head" > "$snapshot/.git/HEAD"
    set --
    base_has_spec=false
    if GIT_OBJECT_DIRECTORY="$objects" git -C "$snapshot" ls-tree -r --name-only HEAD -- .ael 2>/dev/null \
        | grep -v '^\.ael/\.gen/' | grep -q '\.k$'; then
        base_has_spec=true
    fi
    staged_has_spec=false
    if GIT_OBJECT_DIRECTORY="$objects" git -C "$snapshot" ls-tree -r --name-only "$tree" -- .ael 2>/dev/null \
        | grep -v '^\.ael/\.gen/' | grep -q '\.k$'; then
        staged_has_spec=true
    fi
    if [ "$base_has_spec" = false ]; then
        [ "$staged_has_spec" = true ] || exit 0
        set -- --strict
    fi
    export AEL_WORKSPACE_ROOT="$checkout"
    status=0
    {bin} --no-daemon --root "$snapshot" check "$@" </dev/null >"$tmp/check.out" 2>&1 || status=$?
    # Exit 3 means the commit changes `.ael/` against a base that has it.
    if [ "$status" -ne 3 ]; then
        cat "$tmp/check.out"
        exit "$status"
    fi
    if [ "$allow_spec_edit" != true ]; then
        cat "$tmp/check.out"
        if [ -t 2 ] && ( : </dev/tty ) 2>/dev/null; then
            printf 'This commit changes .ael/. Allow spec edit? [y/N] ' >&2
            read -r answer </dev/tty || answer=
            case $answer in
                [yY] | [yY][eE][sS]) ;;
                *) exit 3 ;;
            esac
        else
            echo 'ael: spec/readonly. Ask the user to review intentional changes.' >&2
            exit 3
        fi
    fi
    {bin} --no-daemon --root "$snapshot" check --allow-spec-edit --strict
)
ael_status=$?
[ "$ael_status" -eq 0 ] || exit "$ael_status""#
    )?;
    Ok(mark_command(&body, GIT_SCOPE))
}

impl ConfigFile {
    fn json(&self) -> Result<Object> {
        let Some(contents) = self.contents() else {
            return Ok(Object::new());
        };
        let parse = || -> Result<Object> {
            let StrictJson(Value::Object(doc)) = serde_json::from_slice(&contents.bytes)? else {
                anyhow::bail!("expected a JSON object");
            };
            Ok(doc)
        };
        parse().with_context(|| format!("parsing {}", self.path.display()))
    }
}

fn plan_claude(file: ConfigFile, edit: &Edit) -> Result<Change> {
    let original = file.json()?;
    let mut doc = original.clone();
    claude_events(&mut doc, Some(edit))
        .with_context(|| format!("planning {}", file.path.display()))?;
    let next = if doc == original {
        file.entry.clone()
    } else {
        let mut bytes = serde_json::to_vec_pretty(&doc)?;
        bytes.push(b'\n');
        Some(ConfigEntry::Regular(FileContents {
            bytes,
            mode: file.mode(0o600),
        }))
    };
    Ok(Change { file, next })
}

// serde_json::Value normally accepts duplicate keys and silently discards earlier values.
struct StrictJson(Value);

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = StrictJson;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("JSON without duplicate keys")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut object = Object::new();
                while let Some((key, StrictJson(value))) = map.next_entry::<String, StrictJson>()? {
                    if object.insert(key.clone(), value).is_some() {
                        return Err(serde::de::Error::custom(format!(
                            "duplicate JSON key {key:?}"
                        )));
                    }
                }
                Ok(StrictJson(Value::Object(object)))
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut values = Vec::new();
                while let Some(StrictJson(value)) = seq.next_element()? {
                    values.push(value);
                }
                Ok(StrictJson(Value::Array(values)))
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(StrictJson(Value::Null))
            }
            fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
            fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(StrictJson(value.into()))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}
