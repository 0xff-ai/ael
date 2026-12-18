use std::fmt;
use std::io::{self, IsTerminal as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ael_engine::{KclError, ScanSummary, init_workspace_with_auto_ignores, scan_summary};
use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use fs_err as fs;
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use inquire::ui::{Attributes, Color, RenderConfig, StyleSheet, Styled};
use inquire::{Confirm, InquireError, MultiSelect, Select};
use itertools::Itertools as _;
use owo_colors::{OwoColorize, Stream, Style};

use crate::daemon::client::{DaemonClient, DaemonPaths};
use crate::daemon::{
    DaemonRunConfig, ExposeMode, ServerMode, UiMode, block_on, router::has_embedded_ui,
    run_daemon_blocking,
};
use crate::hook::{State, statuses};
use crate::install::apply_changes;
use crate::skill::{self, SkillDestination, SkillKind, SkillPlan};
use crate::{DEFAULT_SERVE_PORT, USAGE_OR_LOOKUP_EXIT_CODE};

/// 54x6 flush solid vertical-bar rendition of the AEL wordmark (`web/src/wordmark.json`).
const WORDMARK_ROWS: [&str; 6] = [
    "           ▖▌▌▌▖    ▖▖▌▌▌▌▌▌▌▌▌▌▌▌▌▌  ▌▌▌▌▌           ",
    "         ▌▌▌▌▌▌▌▌▖ ▌▌▌▌▌▌▌▘▘▘▘▘▘▘▘▘▘  ▌▌▌▌▌           ",
    "       ▖▌▌▌▌▌▌▌▌▌▌▖▌▌▌▌▌▌▖▖▖▖▖▖▖▖▖▖▖  ▌▌▌▌▌           ",
    "     ▖▌▌▌▌▌▘▘▘▘▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌  ▌▌▌▌▌           ",
    "    ▖▌▌▌▘       ▘▌▌▌▌▌▌▌▌▖▖▖▖▖▖▖▖▖▖▖▖ ▌▌▌▌▌▌▖▖▖▖▖▖▖▖▖▖",
    "▖▖▌▌▌▌▘           ▘▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌ ▘▌▌▌▌▌▌▌▌▌▌▌▌▌▌▌",
];
const SECTION_RULE: &str = "──────────────────────────────────────────────────────";

#[derive(Args)]
pub(crate) struct SetupArgs {
    /// Apply the planned changes without prompting.
    #[arg(long)]
    non_interactive: bool,
    /// Install the agent skills for detected harnesses, for all supported harnesses, or not at all.
    ///
    /// Interactive setup prompts when omitted; `--non-interactive` defaults to `auto`.
    /// Hooks are separate: see `ael hook install`.
    #[arg(long, value_enum)]
    skills: Option<SkillMode>,
    /// Skip the Workbench prompt. Implied by --non-interactive.
    #[arg(long)]
    no_serve: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
enum SkillMode {
    None,
    #[default]
    Auto,
    All,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AgentKind {
    ClaudeCode,
    Codex,
    Cursor,
    OpenCode,
    GeminiCli,
    GitHubCopilot,
    AgentsMd,
}

impl AgentKind {
    const ALL: [Self; 7] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Cursor,
        Self::OpenCode,
        Self::GeminiCli,
        Self::GitHubCopilot,
        Self::AgentsMd,
    ];

    const fn display_name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::OpenCode => "OpenCode",
            Self::GeminiCli => "Gemini CLI",
            Self::GitHubCopilot => "GitHub Copilot",
            Self::AgentsMd => "AGENTS.md",
        }
    }

    const fn cues(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => skill::CLAUDE_CUES,
            Self::Codex => &[".codex"],
            Self::Cursor => &[".cursor", ".cursorrules"],
            Self::OpenCode => &["opencode.json", ".opencode"],
            Self::GeminiCli => &["GEMINI.md", ".gemini"],
            Self::GitHubCopilot => &[".github/copilot-instructions.md"],
            Self::AgentsMd => &["AGENTS.md"],
        }
    }
}

/// A coding agent detected in the repository, with the file that revealed it.
struct Agent {
    kind: AgentKind,
    cue: &'static str,
}

impl Agent {
    const fn name(&self) -> &'static str {
        self.kind.display_name()
    }

    fn detect(root: &Path) -> Vec<Self> {
        AgentKind::ALL
            .into_iter()
            .filter_map(|kind| {
                let cue = kind
                    .cues()
                    .iter()
                    .copied()
                    .find(|cue| metadata(&root.join(cue)).is_ok_and(|entry| entry.is_some()))?;
                Some(Self { kind, cue })
            })
            .collect()
    }
}

enum Workspace {
    Existing { has_spec: bool },
    Fresh,
}

impl Workspace {
    fn inspect(root: &Path) -> Result<(Self, ScanSummary)> {
        let workspace = existing_workspace(&root.join(".ael"))?;
        crate::configure_rayon(crate::RayonMode::Cli);
        let summary = with_progress("Scanning repository AST...", || scan_summary(root))?;
        Ok((workspace, summary))
    }

    fn has_spec(&self) -> bool {
        matches!(self, Self::Existing { has_spec: true })
    }

    /// What `.ael/` will hold once setup has run.
    fn spec_status(&self, root: &Path) -> SpecStatus {
        match self {
            Self::Existing { .. } => SpecStatus::Existing(count_spec_files(&root.join(".ael"))),
            Self::Fresh => SpecStatus::Initialized,
        }
    }
}

const SKILL_PROMPTS: [(SkillKind, &str); 4] = [
    (
        SkillKind::Init,
        "establish the first meaningful specification for this repository",
    ),
    (
        SkillKind::Understand,
        "explain the architecture, invariants, and decisions here",
    ),
    (
        SkillKind::Code,
        "implement or fix code while preserving active contracts",
    ),
    (
        SkillKind::Edit,
        "audit the existing specification against the code and tests, then report gaps",
    ),
];

fn skill_prompt(kind: SkillKind, task: &str, skills_available: bool) -> String {
    let name = kind.name();
    if skills_available {
        format!("Use the {name} skill to {task}.")
    } else {
        let mut chars = task.chars();
        let lead = chars
            .next()
            .expect("non-empty skill task")
            .to_ascii_uppercase();
        format!("Run ael skill show {name}. {lead}{}.", chars.as_str())
    }
}

pub(crate) fn run(root: &Path, args: SetupArgs) -> Result<ExitCode> {
    if !args.non_interactive && !io::stdin().is_terminal() {
        print_error(
            "ael setup needs a terminal. Run `ael setup --non-interactive`, or use `ael init`.",
        );
        return Ok(ExitCode::from(USAGE_OR_LOOKUP_EXIT_CODE));
    }

    match run_wizard(root, args) {
        Err(err)
            if matches!(
                err.downcast_ref::<InquireError>(),
                Some(InquireError::OperationCanceled | InquireError::OperationInterrupted)
            ) =>
        {
            eprintln!("Setup stopped.");
            Ok(ExitCode::SUCCESS)
        }
        result => result,
    }
}

fn run_wizard(root: &Path, args: SetupArgs) -> Result<ExitCode> {
    let root = root
        .canonicalize()
        .with_context(|| format!("resolving {}", root.display()))?;
    let render = setup_render_config(styled_terminal(Stream::Stderr));
    print_splash(!args.non_interactive)?;
    if !args.non_interactive {
        print_step_heading(1, "Workspace")?;
    }
    let started = Instant::now();
    let (workspace, summary) = Workspace::inspect(&root)?;
    print_xray(&summary, started.elapsed().as_millis());
    let agents = Agent::detect(&root);
    if matches!(workspace, Workspace::Existing { .. }) {
        println!(".ael/ already present, leaving it untouched.");
    }
    let has_spec = workspace.has_spec();
    let destinations = match args.skills {
        Some(SkillMode::None) => Vec::new(),
        Some(mode) => SkillDestination::selected(&root, mode == SkillMode::All).to_vec(),
        None if args.non_interactive => SkillDestination::selected(&root, false).to_vec(),
        None => choose_skills(&root, render)?,
    };
    let skills = SkillPlan::install_to(&root, &destinations)?;
    for note in &skills.notes {
        println!("{note}");
    }
    if !args.non_interactive && !confirm_planned_changes(&root, &workspace, &skills, render)? {
        eprintln!("\nSetup stopped. No files were written.");
        return Ok(ExitCode::SUCCESS);
    }
    let spec = workspace.spec_status(&root);
    execute_setup(&root, &workspace)?;

    {
        let mut out = io::stdout().lock();
        let mut skill_paths = Vec::new();
        apply_changes(&skills.changes)?;
        for change in &skills.changes {
            let path = change.file.path.strip_prefix(&root).unwrap();
            if change.next.is_some() {
                skill_paths.push(path.display().to_string());
            }
            write_ok(&mut out, path.display(), change.action())?;
        }
        let report = Report {
            summary: &summary,
            spec,
            agents: &agents,
            skills: &skill_paths,
            skills_available: !destinations.is_empty(),
        };
        report.write(&mut out, &root)?;
    }

    if args.non_interactive || args.no_serve || !has_spec {
        return Ok(ExitCode::SUCCESS);
    }
    let serve = choose_serve(render)?;
    if serve != Serve::No {
        if let Some(server) = running_http_server(&root) {
            if server.serves_ui {
                println!("Workbench is already running at {}", server.url);
            } else {
                println!(
                    "AEL is serving its API at {}. The Workbench page is unavailable.",
                    server.url
                );
            }
            return Ok(ExitCode::SUCCESS);
        }
        run_daemon_blocking(DaemonRunConfig {
            root,
            workspaces: Vec::new(),
            mode: ServerMode::Http {
                addr: SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_SERVE_PORT)),
                ui: UiMode::Embedded,
                expose: if serve == Serve::Tailscale {
                    ExposeMode::Tailscale
                } else {
                    ExposeMode::Local
                },
            },
            idle_secs: 0,
            foreground: true,
        })?;
    }
    Ok(ExitCode::SUCCESS)
}

fn claude_on_machine() -> bool {
    let home = std::env::var_os("HOME").filter(|value| !value.is_empty());
    #[cfg(windows)]
    let home = home.or_else(|| std::env::var_os("USERPROFILE").filter(|value| !value.is_empty()));
    crate::doctor::on_path("claude")
        || home.is_some_and(|dir| Path::new(&dir).join(".claude").symlink_metadata().is_ok())
}

fn choose_skills(root: &Path, render: RenderConfig<'_>) -> Result<Vec<SkillDestination>> {
    let defaults: &[usize] = if skill::has_claude_cue(root) || claude_on_machine() {
        &[0, 1]
    } else {
        &[0]
    };
    Ok(MultiSelect::new(
        "Install agent skills for:",
        vec![SkillDestination::Agents, SkillDestination::ClaudeCode],
    )
    .with_default(defaults)
    .with_help_message("Space to toggle, Enter to continue")
    .with_render_config(render)
    .prompt()?)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Serve {
    Local,
    Tailscale,
    No,
}

impl fmt::Display for Serve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Local => "On this machine (localhost)",
            Self::Tailscale => "Over Tailscale (HTTPS on your tailnet)",
            Self::No => "Not now",
        })
    }
}

/// Ask whether to open the Workbench, offering Tailscale only when its CLI is installed.
fn choose_serve(render: RenderConfig<'_>) -> Result<Serve> {
    let mut options = vec![Serve::Local];
    if crate::doctor::on_path("tailscale") {
        options.push(Serve::Tailscale);
    }
    options.push(Serve::No);
    let start = if has_embedded_ui() {
        0
    } else {
        options.len() - 1
    };
    Ok(Select::new("Open in Workbench (ael serve)?", options)
        .with_starting_cursor(start)
        .with_help_message("Arrow keys to choose, Enter to continue")
        .with_render_config(render)
        .prompt()?)
}

enum SpecStatus {
    Initialized,
    Existing(usize),
}

impl fmt::Display for SpecStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Initialized => f.write_str(".ael/ initialized; your agent writes the first spec"),
            Self::Existing(0) => f.write_str(".ael/ present, with no spec files yet"),
            Self::Existing(1) => f.write_str("1 spec file in .ael/"),
            Self::Existing(count) => write!(f, "{count} spec files in .ael/"),
        }
    }
}

fn count_spec_files(dir: &Path) -> usize {
    let Ok(entries) = dir.read_dir() else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_file() => {
                    usize::from(path.extension().is_some_and(|ext| ext == "k"))
                }
                Ok(kind)
                    if kind.is_dir()
                        && !matches!(entry.file_name().to_str(), Some(".gen" | ".git")) =>
                {
                    count_spec_files(&path)
                }
                _ => 0,
            }
        })
        .sum()
}

/// The closing summary: what setup found and wrote, and what to do next.
struct Report<'a> {
    summary: &'a ScanSummary,
    spec: SpecStatus,
    agents: &'a [Agent],
    skills: &'a [String],
    skills_available: bool,
}

impl Report<'_> {
    fn write(&self, out: &mut impl io::Write, root: &Path) -> io::Result<()> {
        let bold = |text: &str| styled(text, Style::new().bold(), Stream::Stdout);
        let dim = |text: &str| styled(text, Style::new().dimmed(), Stream::Stdout);
        let rule = dim(SECTION_RULE);
        let row = |out: &mut dyn io::Write, label: &str, value: &str| {
            writeln!(out, "  {}  {value}", dim(&format!("{label:<6}")))
        };

        writeln!(out, "\n{rule}\n\n{}\n", bold("Findings"))?;
        let summary = self.summary;
        let mut code = format!(
            "{}, {}, {}",
            quantity(summary.file_count, "file", "files"),
            quantity(summary.language_count, "language", "languages"),
            quantity(summary.directory_count, "directory", "directories"),
        );
        if summary.edge_count > 0 {
            code.push_str(", ");
            code.push_str(&quantity(
                summary.edge_count,
                "cross-directory import",
                "cross-directory imports",
            ));
        }
        row(out, "Code", &code)?;
        row(out, "Spec", &self.spec.to_string())?;
        let has_claude_skills = self.skills.iter().any(|path| path.starts_with(".claude/"));
        let agents = if self.agents.is_empty() {
            match (
                self.skills.iter().any(|path| path.starts_with(".agents/")),
                has_claude_skills,
            ) {
                (false, false) => "none detected",
                (true, false) => "none detected (installed shared .agents/skills)",
                (false, true) => "none detected (installed .claude/skills)",
                (true, true) => "none detected (installed .agents/skills and .claude/skills)",
            }
            .to_owned()
        } else {
            self.agents
                .iter()
                .map(|agent| {
                    let name = agent.name();
                    if name == agent.cue {
                        name.to_owned()
                    } else {
                        format!("{name} ({})", agent.cue)
                    }
                })
                .join(", ")
        };
        row(out, "Agents", &agents)?;
        let skills = if self.skills.is_empty() {
            "none installed".to_owned()
        } else {
            self.skills.join(", ")
        };
        row(out, "Skills", &skills)?;

        let hooks = statuses(root, false);
        let git = &hooks.git_pre_commit;
        let claude = self
            .agents
            .iter()
            .any(|agent| agent.kind == AgentKind::ClaudeCode)
            || hooks.claude_code.state != State::Missing
            || has_claude_skills;
        let global_pi = crate::hook::pi_status(root, true);
        let pi = if hooks.pi.state != State::Missing {
            Some((&hooks.pi, "ael hook install pi"))
        } else if global_pi.state != State::Missing {
            Some((&global_pi, "ael hook install pi --global"))
        } else {
            root.join(".pi")
                .is_dir()
                .then_some((&hooks.pi, "ael hook install pi"))
        };
        let git_repo = git.path.is_some() || git.error.is_some();
        let mut hook_states = Vec::new();
        if claude {
            hook_states.push(format!(
                "Claude Code {}",
                hooks.claude_code.state.setup_label()
            ));
        }
        if let Some((status, _)) = pi {
            hook_states.push(format!("Pi {}", status.state.setup_label()));
        }
        if git.error.is_some() {
            hook_states.push("Git pre-commit unavailable (see below)".to_owned());
        } else if git_repo {
            hook_states.push(format!("Git pre-commit {}", git.state.setup_label()));
        }
        if !hook_states.is_empty() {
            row(out, "Hooks", &hook_states.join(", "))?;
        }

        let mut commands = Vec::new();
        if claude && hooks.claude_code.state != State::Installed {
            commands.push((
                "ael hook install claude-code",
                "Check edits during Claude Code sessions",
            ));
        }
        if let Some((status, command)) = pi
            && status.state != State::Installed
        {
            commands.push((command, "Check edits during Pi sessions"));
        }
        if git_repo && git.error.is_none() && git.state != State::Installed {
            commands.push((
                "ael hook install git-pre-commit",
                "Check staged changes before each commit",
            ));
        }
        if !commands.is_empty() || git.error.is_some() {
            writeln!(
                out,
                "\n{rule}\n\n{}  {}\n",
                bold("Run checks automatically"),
                dim("(optional)")
            )?;
            for (command, purpose) in &commands {
                writeln!(
                    out,
                    "  {}  {}",
                    bold(&format!("{command:<31}")),
                    dim(purpose)
                )?;
            }
            if let Some(error) = &git.error {
                if !commands.is_empty() {
                    writeln!(out)?;
                }
                writeln!(out, "  {}", dim("Git pre-commit can't be installed here:"))?;
                for line in wrap(error, 68) {
                    writeln!(out, "  {}", dim(&line))?;
                }
            }
        }
        write_handoff(
            out,
            matches!(self.spec, SpecStatus::Existing(1..)),
            self.skills_available,
        )
    }
}

/// The last thing setup prints: a celebratory hand-off with a prompt card for every skill.
fn write_handoff(
    out: &mut impl io::Write,
    has_spec: bool,
    skills_available: bool,
) -> io::Result<()> {
    writeln!(out)?;
    write_facet_bar(out, styled_terminal(Stream::Stdout))?;
    let done = styled(
        "✓ AEL is set up.",
        Style::new().green().bold(),
        Stream::Stdout,
    );
    let next = styled(
        "Your coding agent takes it from here.",
        Style::new().bold(),
        Stream::Stdout,
    );
    writeln!(out, "\n{done} {next}\n")?;
    let how = styled(
        "Start your coding agent at the repository root and paste a prompt:",
        Style::new().dimmed(),
        Stream::Stdout,
    );
    writeln!(out, "{how}\n")?;
    let color = styled_terminal(Stream::Stdout);
    for &(kind, task) in &SKILL_PROMPTS {
        let name = kind.name();
        let prompt = skill_prompt(kind, task, skills_available);
        if kind == SkillKind::Init && has_spec {
            let check = styled("✓", Style::new().green().bold(), Stream::Stdout);
            let label = styled(name, Style::new().dimmed(), Stream::Stdout);
            let text = styled(&prompt, Style::new().dimmed(), Stream::Stdout);
            writeln!(out, "  {check} {label}\n  {text}\n")?;
        } else {
            let label = if color {
                styled(
                    &format!(" {name} "),
                    Style::new().reversed(),
                    Stream::Stdout,
                )
            } else {
                name.to_owned()
            };
            let text = styled(&prompt, Style::new().bold(), Stream::Stdout);
            // One line: the terminal soft-wraps it, so a copy pastes without stray line breaks.
            writeln!(out, "  {label}\n  {text}\n")?;
        }
    }
    Ok(())
}

/// The four facets and their brand colors, as the splash and the hand-off draw them.
const FACETS: [(&str, (u8, u8, u8)); 4] = [
    ("Intent", (155, 114, 224)),
    ("Architecture", (77, 144, 232)),
    ("Behavior", (45, 179, 134)),
    ("Reasoning", (214, 152, 46)),
];

fn write_facet_bar(out: &mut impl io::Write, color: bool) -> io::Result<()> {
    for (idx, (_, (r, g, b))) in FACETS.iter().enumerate() {
        if idx > 0 {
            write!(out, "  ")?;
        }
        let bar = "▌".repeat(12);
        if color {
            write!(out, "{}", bar.truecolor(*r, *g, *b))?;
        } else {
            write!(out, "{bar}")?;
        }
    }
    writeln!(out)
}

impl State {
    fn setup_label(self) -> &'static str {
        match self {
            State::Installed => "installed",
            State::Partial => "partly installed",
            State::Missing => "not installed",
            State::Stale => "out of date",
        }
    }
}

fn quantity(count: usize, singular: &str, plural: &str) -> String {
    let unit = if count == 1 { singular } else { plural };
    format!("{} {unit}", thousands(count))
}

/// `15505` as `15,505`.
fn thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Wrap `text` at word boundaries so no line exceeds `width` characters, unless one word does.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

struct RunningServer {
    url: String,
    serves_ui: bool,
}

fn running_http_server(root: &Path) -> Option<RunningServer> {
    let info = DaemonPaths::new(root).read_info()?;
    block_on(async {
        let live = DaemonClient::new(info.socket).health().await.ok()?;
        if live.root != root {
            return None;
        }
        let url = live.http_url?;
        let serves_ui = workbench_page_is_available(&url).await;
        Some(RunningServer { url, serves_ui })
    })
}

async fn workbench_page_is_available(url: &str) -> bool {
    let page = async {
        let url = reqwest::Url::parse(url)?.join("/")?;
        let response = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(1))
            .build()?
            .get(url)
            .send()
            .await?;
        Ok::<_, anyhow::Error>(response.status())
    };
    page.await
        .is_ok_and(|status| status == reqwest::StatusCode::OK)
}

fn styled_terminal(stream: Stream) -> bool {
    let is_terminal = match stream {
        Stream::Stdout => io::stdout().is_terminal(),
        Stream::Stderr => io::stderr().is_terminal(),
    };
    is_terminal
        && std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
        && std::env::var_os("TERM").is_none_or(|value| value != "dumb")
}

fn styled(text: &str, style: Style, stream: Stream) -> String {
    let style = if styled_terminal(stream) {
        style
    } else {
        Style::new()
    };
    text.if_supports_color(stream, |label| label.style(style))
        .to_string()
}

pub(crate) fn print_error(error: impl fmt::Display) {
    let prefix = styled("error:", Style::new().red(), Stream::Stderr);
    eprintln!("{prefix} {error}");
}

fn setup_render_config(use_color: bool) -> RenderConfig<'static> {
    let mut render = RenderConfig::empty();
    if !use_color {
        return render;
    }
    render.prompt = StyleSheet::new().with_attr(Attributes::BOLD);
    render
        .with_prompt_prefix(Styled::new("?").with_fg(Color::LightBlue))
        .with_answered_prompt_prefix(Styled::new(">").with_fg(Color::DarkGreen))
        .with_highlighted_option_prefix(Styled::new(">").with_fg(Color::LightBlue))
        .with_selected_checkbox(Styled::new("[x]").with_fg(Color::DarkGreen))
        .with_unselected_checkbox(Styled::new("[ ]").with_fg(Color::DarkGrey))
        .with_help_message(StyleSheet::new().with_fg(Color::DarkGrey))
}

fn with_progress<T>(message: &'static str, work: impl FnOnce() -> T) -> T {
    let visible = styled_terminal(Stream::Stderr);
    let target = if visible {
        ProgressDrawTarget::stderr()
    } else {
        ProgressDrawTarget::hidden()
    };
    let bar = ProgressBar::with_draw_target(None, target);
    if visible {
        let style = ProgressStyle::with_template("{spinner:.blue} {msg:.dim}")
            .expect("valid setup spinner template")
            .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", " "]);
        bar.set_style(style);
        bar.set_message(message);
        bar.enable_steady_tick(Duration::from_millis(80));
    }
    let result = work();
    bar.finish_and_clear();
    result
}

fn write_ok(
    out: &mut impl io::Write,
    subject: impl fmt::Display,
    detail: impl fmt::Display,
) -> io::Result<()> {
    let ok = styled("ok", Style::new().green(), Stream::Stdout);
    let detail = format!("({detail})");
    let metadata = styled(&detail, Style::new().dimmed(), Stream::Stdout);
    writeln!(out, "{ok} {subject} {metadata}")
}

fn print_step_heading(step: u8, title: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let rule = styled(SECTION_RULE, Style::new().dimmed(), Stream::Stdout);
    let label = styled(
        &format!("Step {step}: {title}"),
        Style::new().bold(),
        Stream::Stdout,
    );
    writeln!(out, "\n{rule}\n\n{label}\n")
}

fn print_splash(interactive: bool) -> io::Result<()> {
    let mut out = io::stdout().lock();
    let color = styled_terminal(Stream::Stdout);
    writeln!(out)?;
    for row in WORDMARK_ROWS {
        if color {
            writeln!(out, "{}", row.bold())?;
        } else {
            writeln!(out, "{row}")?;
        }
    }
    writeln!(out)?;
    write_facet_bar(&mut out, color)?;
    for (idx, (label, (r, g, b))) in FACETS.iter().enumerate() {
        let padded = if idx + 1 < FACETS.len() {
            format!("{label:<14}")
        } else {
            (*label).to_owned()
        };
        if color {
            write!(out, "{}", padded.truecolor(*r, *g, *b).bold())?;
        } else {
            write!(out, "{padded}")?;
        }
    }
    writeln!(out, "\n")?;

    let title = styled(
        "Agentic Engineering Language (AEL)",
        Style::new().bold(),
        Stream::Stdout,
    );
    let version = styled(
        concat!("v", env!("CARGO_PKG_VERSION")),
        Style::new().dimmed(),
        Stream::Stdout,
    );
    let body = |line: &str| styled(line, Style::new().dimmed(), Stream::Stdout);
    writeln!(out, "{title}  {version}\n")?;
    writeln!(
        out,
        "{}",
        body("Coding agents write code faster than people can understand it.")
    )?;
    writeln!(
        out,
        "{}",
        body("AEL is an open, machine-checked representation of a codebase's")
    )?;
    writeln!(
        out,
        "{}",
        body("intent, architecture, behavior, and reasoning, bound to source")
    )?;
    writeln!(
        out,
        "{}",
        body("code so it stays readable and true as agents change the code.")
    )?;

    if interactive {
        let rule = styled(SECTION_RULE, Style::new().dimmed(), Stream::Stdout);
        let heading = styled("What setup will do", Style::new().bold(), Stream::Stdout);
        let note = styled(
            "(nothing is written until you confirm)",
            Style::new().dimmed(),
            Stream::Stdout,
        );
        writeln!(out, "\n{rule}\n")?;
        writeln!(out, "{heading}  {note}\n")?;
        writeln!(
            out,
            "  1. Inspect this repository and initialize `.ael/` if needed"
        )?;
        writeln!(
            out,
            "  2. Preview every file change, including the agent skills"
        )?;
        writeln!(
            out,
            "  3. Summarize what it found and hand off to your coding agent"
        )?;
    } else {
        writeln!(out)?;
    }
    Ok(())
}

fn confirm_planned_changes(
    root: &Path,
    workspace: &Workspace,
    skill_plan: &SkillPlan,
    render: RenderConfig<'_>,
) -> Result<bool> {
    let workspace: &[&str] = match workspace {
        Workspace::Fresh => &[".ael/kcl.mod", ".ael/.gitignore", ".ael/.gen/"],
        Workspace::Existing { .. } => &[],
    };
    let skills: Vec<_> = skill_plan
        .changes
        .iter()
        .filter_map(|change| {
            let action = change.planned_action()?;
            let path = change.file.path.strip_prefix(root).unwrap();
            Some((path.display().to_string(), action))
        })
        .collect();
    if workspace.is_empty() && skills.is_empty() {
        return Ok(true);
    }

    print_step_heading(2, "Planned changes")?;
    {
        let mut out = io::stdout().lock();
        let width = workspace
            .iter()
            .map(|path| path.len())
            .chain(skills.iter().map(|(path, _)| path.chars().count()))
            .max()
            .unwrap_or(0);
        if !workspace.is_empty() {
            write_change_group(
                &mut out,
                "AEL workspace",
                "Where the spec of this repository's intent, architecture, behavior, and reasoning lives.",
            )?;
            for path in workspace {
                write_planned_change(&mut out, path, "create", width, planned_note(path))?;
            }
        }
        if !skills.is_empty() {
            if !workspace.is_empty() {
                writeln!(out)?;
            }
            write_change_group(
                &mut out,
                "Agent skills",
                "Guide your agent through first specifications, revisions, and code changes.",
            )?;
            for (path, action) in &skills {
                write_planned_change(&mut out, path, action, width, planned_note(path))?;
            }
        }
        let note = styled(
            "No hooks are installed. Nothing is written until you confirm.",
            Style::new().dimmed(),
            Stream::Stdout,
        );
        writeln!(out, "\n  {note}\n")?;
    }

    Ok(Confirm::new("Apply these changes?")
        .with_default(true)
        .with_help_message("Press Enter to apply, or n / Esc to cancel without writing")
        .with_render_config(render)
        .prompt()?)
}

/// What a file setup writes is for, in a few words.
fn planned_note(path: &str) -> &'static str {
    match path {
        ".ael/kcl.mod" => "package manifest, with ignores detected in this repository",
        ".ael/.gitignore" => "keeps generated files out of Git",
        ".ael/.gen/" => "generated files that AEL rebuilds",
        path if path.starts_with(".claude/") => "the same skill, for Claude Code",
        _ => "read by Codex, Cursor, OpenCode, Pi, and other agents",
    }
}

fn write_change_group(out: &mut impl io::Write, title: &str, purpose: &str) -> io::Result<()> {
    let title = styled(title, Style::new().bold(), Stream::Stdout);
    let purpose = styled(purpose, Style::new().dimmed(), Stream::Stdout);
    writeln!(out, "  {title}\n  {purpose}\n")
}

fn write_planned_change(
    out: &mut impl io::Write,
    path: &str,
    action: &str,
    width: usize,
    note: &str,
) -> io::Result<()> {
    let badge = match action {
        "create" => styled("create", Style::new().green(), Stream::Stdout),
        other => styled(other, Style::new().yellow(), Stream::Stdout),
    };
    let subject = styled(
        &format!("{path:<width$}"),
        Style::new().truecolor(77, 144, 232),
        Stream::Stdout,
    );
    let note = styled(note, Style::new().dimmed(), Stream::Stdout);
    writeln!(out, "    [{badge}] {subject}  {note}")
}

fn print_xray(summary: &ScanSummary, elapsed_ms: u128) {
    let dim = |text: &str| styled(text, Style::new().dimmed(), Stream::Stdout);
    let heading = styled("X-ray", Style::new().bold(), Stream::Stdout);
    let elapsed = if elapsed_ms < 1000 {
        format!("{elapsed_ms} ms")
    } else {
        format!("{:.1} s", elapsed_ms as f64 / 1000.0)
    };
    println!("{heading}  {}\n", dim(&format!("scanned in {elapsed}")));
    println!(
        "  {} in {}, {}",
        quantity(summary.file_count, "file", "files"),
        quantity(summary.directory_count, "directory", "directories"),
        quantity(summary.language_count, "language", "languages"),
    );
    println!(
        "  {}, {}",
        quantity(summary.symbol_count, "symbol", "symbols"),
        quantity(
            summary.edge_count,
            "cross-directory import",
            "cross-directory imports"
        ),
    );
    let remaining = summary.directory_count - summary.top_directories.len();
    if remaining > 0 {
        println!("\n  {}", dim("Largest directories"));
        let names: Vec<String> = summary
            .top_directories
            .iter()
            .map(|(dir, _)| {
                let mut display = dir.chars().flat_map(char::escape_default);
                let name: String = display.by_ref().take(48).collect();
                let suffix = if display.next().is_some() { "..." } else { "" };
                format!("{name}{suffix}")
            })
            .collect();
        let width = names
            .iter()
            .map(|name| name.chars().count())
            .max()
            .unwrap_or(0);
        for (name, (_, count)) in names.iter().zip(&summary.top_directories) {
            println!(
                "    {name:<width$}  {}",
                dim(&quantity(*count, "file", "files"))
            );
        }
        println!(
            "    {}",
            dim(&format!(
                "and {} (run `ael scan` to see them)",
                quantity(remaining, "more directory", "more directories")
            ))
        );
    }
    println!();
}

fn metadata(path: &Path) -> io::Result<Option<std::fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(entry) => Ok(Some(entry)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn existing_workspace(dir: &Path) -> Result<Workspace> {
    let Some(entry) = metadata(dir)? else {
        return Ok(Workspace::Fresh);
    };
    ensure!(
        entry.is_dir(),
        "{} must be a local directory",
        dir.display()
    );
    let has_spec = contains_spec(dir).with_context(|| format!("reading {}", dir.display()))?;
    if has_spec || metadata(&dir.join("kcl.mod"))?.is_some() {
        Ok(Workspace::Existing { has_spec })
    } else {
        Ok(Workspace::Fresh)
    }
}

fn contains_spec(dir: &Path) -> io::Result<bool> {
    for entry in dir.read_dir()? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_file() && path.extension().is_some_and(|ext| ext == "k") {
            return Ok(true);
        }
        if kind.is_dir()
            && !matches!(entry.file_name().to_str(), Some(".gen" | ".git"))
            && contains_spec(&path)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn execute_setup(root: &Path, workspace: &Workspace) -> Result<()> {
    match workspace {
        Workspace::Existing { .. } => Ok(()),
        Workspace::Fresh => with_setup_workspace(root, |out| initialize_setup(root, out)),
    }
}

/// Run `initialize` against a fresh `.ael/`, removing only what it created if it fails.
fn with_setup_workspace(
    root: &Path,
    initialize: impl FnOnce(&mut Vec<u8>) -> Result<()>,
) -> Result<()> {
    // Serialize setup invocations even when the user has already created an empty .ael directory.
    #[cfg(unix)]
    let repo_dir = fs::File::open(root)?;
    #[cfg(unix)]
    repo_dir.lock()?;
    #[cfg(windows)]
    let _guard = crate::install::directory_lock(root)?;
    let dir = root.join(".ael");
    ensure!(
        matches!(existing_workspace(&dir)?, Workspace::Fresh),
        ".ael/ appeared during setup; rerun the command"
    );
    let mut new_paths = Vec::new();
    for name in ["kcl.mod", ".gitignore", ".gen"] {
        let path = dir.join(name);
        match metadata(&path)? {
            None => new_paths.push(path),
            Some(entry) => ensure!(
                !entry.file_type().is_symlink(),
                "{} is a symlink",
                path.display()
            ),
        }
    }
    let created_dir = metadata(&dir)?.is_none();
    if created_dir {
        fs::create_dir(&dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let mut output = Vec::new();
    let result = initialize(&mut output);
    if result.is_ok() {
        io::stdout().lock().write_all(&output)?;
        return result;
    }
    // Both initializers report conflicts before writing. Files that appeared meanwhile belong
    // to the initializer that won the race.
    if let Err(err) = &result
        && matches!(
            err.downcast_ref::<KclError>(),
            Some(KclError::InitConflict(_))
        )
    {
        return result;
    }
    let cleanup = (|| -> Result<()> {
        for path in new_paths {
            if let Some(entry) = metadata(&path)? {
                if entry.is_dir() {
                    fs::remove_dir_all(&path)?;
                } else {
                    fs::remove_file(&path)?;
                }
            }
        }
        if created_dir {
            fs::remove_dir(&dir)?;
        }
        Ok(())
    })();
    match (result, cleanup) {
        (result, Ok(())) => result,
        (Err(err), Err(cleanup)) => {
            Err(err.context(format!("rolling back .ael/ also failed: {cleanup:#}")))
        }
        (_, Err(err)) => Err(err).context("rolling back .ael/"),
    }
}

fn initialize_setup(root: &Path, out: &mut impl io::Write) -> Result<()> {
    let report = init_workspace_with_auto_ignores(root, None, &[], &[])?;
    for file in report.created_files {
        write_ok(
            out,
            file.strip_prefix(root).unwrap_or(&file).display(),
            "created",
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ael_testkit::TestRepo;

    #[test]
    fn setup_leaves_a_concurrently_created_manifest_intact() {
        let repo = TestRepo::non_git();
        let manifest = "[package]\nname = \"another_initializer\"\n";
        let err = with_setup_workspace(repo.root(), |_| {
            repo.write(".ael/kcl.mod", manifest);
            init_workspace_with_auto_ignores(repo.root(), None, &[], &[])?;
            Ok(())
        })
        .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<ael_engine::KclError>(),
            Some(ael_engine::KclError::InitConflict(_))
        ));
        assert_eq!(
            fs::read_to_string(repo.path(".ael/kcl.mod")).unwrap(),
            manifest
        );
    }

    #[test]
    fn setup_removes_a_workspace_it_created_when_initialization_fails() {
        let repo = TestRepo::non_git();
        let err = with_setup_workspace(repo.root(), |out| {
            initialize_setup(repo.root(), out)?;
            anyhow::bail!("injected failure after initialization")
        })
        .unwrap_err();
        assert!(err.to_string().contains("injected failure"), "{err:#}");
        assert!(!repo.path(".ael").exists());

        with_setup_workspace(repo.root(), |out| initialize_setup(repo.root(), out)).unwrap();
        assert!(repo.path(".ael/kcl.mod").is_file());
        assert!(repo.path(".ael/.gen").is_dir());
    }

    #[test]
    fn detects_project_instructions() {
        let repo = TestRepo::non_git();
        let agents = Agent::detect(repo.root());
        assert!(agents.is_empty());

        repo.write("CLAUDE.md", "Project instructions\n");
        repo.write("AGENTS.md", "Agent instructions\n");
        let agents = Agent::detect(repo.root());
        let found: Vec<_> = agents
            .iter()
            .map(|agent| (agent.name(), agent.cue))
            .collect();
        assert_eq!(
            found,
            [("Claude Code", "CLAUDE.md"), ("AGENTS.md", "AGENTS.md")]
        );
    }

    #[test]
    fn every_agent_prompt_starts_with_the_skill() {
        for &(kind, task) in &SKILL_PROMPTS {
            let installed = skill_prompt(kind, task, true);
            assert!(
                installed.starts_with(&format!("Use the {} skill", kind.name())),
                "{installed}"
            );
            let fallback = skill_prompt(kind, task, false);
            assert!(
                fallback.starts_with(&format!("Run ael skill show {}.", kind.name())),
                "{fallback}"
            );
        }

        let mut fresh = Vec::new();
        write_handoff(&mut fresh, false, true).unwrap();
        let fresh = String::from_utf8(fresh).unwrap();
        assert!(!fresh.contains("✓ ael-init"), "{fresh}");
        for &(kind, task) in &SKILL_PROMPTS {
            assert!(fresh.contains(&skill_prompt(kind, task, true)), "{fresh}");
        }

        let mut existing = Vec::new();
        write_handoff(&mut existing, true, true).unwrap();
        let existing = String::from_utf8(existing).unwrap();
        assert!(existing.contains("✓ ael-init"), "{existing}");
        assert!(!existing.contains("✓ ael-edit"), "{existing}");
    }

    #[test]
    fn thousands_groups_digits() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(15505), "15,505");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn wrap_breaks_at_words() {
        assert_eq!(wrap("aa bb cc", 5), ["aa bb", "cc"]);
        assert_eq!(wrap("toolongword x", 4), ["toolongword", "x"]);
        assert!(wrap("", 10).is_empty());
    }

    #[test]
    fn detects_an_existing_spec() {
        let repo = TestRepo::non_git();
        repo.write(".ael/system.k", "An existing spec\n");
        assert!(matches!(
            Workspace::inspect(repo.root()).unwrap().0,
            Workspace::Existing { has_spec: true }
        ));
    }
}
