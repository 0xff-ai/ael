use std::fmt;
use std::fs;
use std::io::{self, IsTerminal as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ael_engine::{
    CheckOptions, KclError, ScanSummary, SpecDir, SpecPath, init_workspace_with_auto_ignores,
    scan_summary,
};
use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use inquire::ui::{Attributes, Color, RenderConfig, StyleSheet, Styled};
use inquire::{Confirm, InquireError, MultiSelect, Select};
use owo_colors::{OwoColorize, Stream, Style};
use rustix::fs::{FlockOperation, flock};

use crate::daemon::client::{DaemonClient, read_daemon_info};
use crate::daemon::{DaemonRunConfig, block_on, router::has_embedded_ui, run_daemon_blocking};
use crate::hook::{Integration, IntegrationPreview, install_integrations, preview_integrations};
use crate::{DEFAULT_SERVE_PORT, USAGE_OR_LOOKUP_EXIT_CODE, open_engine};

const STARTER_SYSTEM_K: &str = "import ael\n\nael.Component(\"core\") {\n    title = \"Core\"\n    statement = \"Starter root component.\"\n}\n";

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
    /// Use the detected or explicitly requested defaults without prompting.
    #[arg(short, long)]
    yes: bool,
    /// Choose how to initialize the architecture.
    #[arg(long, value_enum, default_value = "auto")]
    mode: InitMode,
    /// Choose detected defaults, all available integrations, or none.
    #[arg(long, value_enum, default_value = "auto")]
    hooks: HookMode,
    /// Skip the Workbench prompt. Implied by --yes.
    #[arg(long)]
    no_serve: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
enum InitMode {
    #[default]
    Auto,
    Agent,
    Greenfield,
    Skip,
}

impl InitMode {
    fn choices(file_count: usize) -> &'static [Self] {
        if file_count == 0 {
            &[Self::Greenfield, Self::Skip]
        } else {
            &[Self::Agent, Self::Skip]
        }
    }

    fn resolve(self, file_count: usize) -> Self {
        match self {
            Self::Auto => Self::choices(file_count)[0],
            explicit => explicit,
        }
    }
}

impl fmt::Display for InitMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Auto => "Detect from source",
            Self::Agent => "Author with your agent (recommended)",
            Self::Greenfield => "New project (spec-first)",
            Self::Skip => "Skip spec initialization",
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
enum HookMode {
    None,
    #[default]
    Auto,
    All,
}

impl HookMode {
    fn available(root: &Path) -> Vec<Integration> {
        use Integration::*;
        let mut integrations = vec![Skill, Claude];
        if root.join(".git").exists() {
            integrations.push(Git);
        }
        integrations
    }

    fn defaults(self, root: &Path, _has_spec: bool) -> Vec<Integration> {
        match self {
            Self::None => Vec::new(),
            Self::All => Self::available(root),
            Self::Auto => {
                let claude = root.join(".claude").is_dir() || root.join("CLAUDE.md").is_file();
                Self::available(root)
                    .into_iter()
                    .filter(|integration| match integration {
                        Integration::Claude => claude,
                        _ => true,
                    })
                    .collect()
            }
        }
    }
}

impl fmt::Display for Integration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Skill => "Universal agent skill",
            Self::Claude => "Claude Code hooks and skill",
            Self::Git => "Git pre-commit hook",
        })
    }
}

enum Workspace {
    Existing { has_spec: bool },
    Fresh(ScanSummary),
}

impl Workspace {
    fn inspect(root: &Path) -> Result<Self> {
        if let Some(has_spec) = existing_workspace(&root.join(".ael"))? {
            return Ok(Self::Existing { has_spec });
        }
        Ok(Self::Fresh(with_progress(
            "Scanning repository AST...",
            || scan_summary(root),
        )))
    }
}

enum SetupPlan {
    Existing { has_spec: bool },
    Agent,
    Greenfield { starter: bool },
    Skip,
}

impl SetupPlan {
    fn has_spec(&self) -> bool {
        matches!(
            self,
            Self::Existing { has_spec: true } | Self::Greenfield { starter: true }
        )
    }

    fn agent_prompt(&self) -> &'static str {
        match self {
            Self::Existing { has_spec: true } => {
                "Read ael doc onboarding and ael doc authoring, inspect the existing .ael/ spec with ael reconcile, and refine the highest-risk boundaries and invariants with evidence from code and tests."
            }
            Self::Existing { has_spec: false } | Self::Agent => {
                "Read ael doc onboarding and follow its meet-in-the-middle reflexion loop: gather bounded facts with ael scan, write an ownership-only .ael/system.k draft, iterate with ael reconcile, add intent-backed forbids and deepen by risk (R0-R4), then verify with ael check --strict --depth and ael lock."
            }
            Self::Greenfield { .. } => {
                "Read ael doc authoring. Declare components, forbids, invariants, and decisions in .ael/ before writing code. Run ael check, then use impl.Bind to attach code and verifiers as they land."
            }
            Self::Skip => {
                "Read ael doc onboarding, run ael scan, and propose conceptual components and boundaries for .ael/system.k."
            }
        }
    }
}

pub(crate) fn run(root: &Path, args: SetupArgs) -> Result<ExitCode> {
    if !args.yes && !io::stdin().is_terminal() {
        print_error(
            "ael setup needs a terminal. Run `ael setup --yes`, or use `ael init` and `ael hook install ...`.",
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
    print_splash(!args.yes)?;
    if !args.yes {
        print_step_heading(1, "Workspace")?;
    }
    let started = Instant::now();
    let workspace = Workspace::inspect(&root)?;
    if let Workspace::Fresh(summary) = &workspace {
        print_xray(summary, started.elapsed().as_millis());
    }
    let plan = choose_spec(workspace, &args, render)?;
    let has_spec = plan.has_spec();
    let integrations = choose_integrations(&root, &args, render, has_spec)?;
    if !args.yes && !confirm_planned_changes(&root, &plan, &integrations, render)? {
        eprintln!("\nSetup stopped. No files were written.");
        return Ok(ExitCode::SUCCESS);
    }
    let prompt = plan.agent_prompt();
    if !execute_setup(&root, plan)? {
        return Ok(ExitCode::from(1));
    }

    {
        let mut out = io::stdout().lock();
        install_integrations(&root, &integrations, |path, action| {
            write_ok(&mut out, path.display(), action)
        })?;
        let heading = styled("Next agent prompt", Style::new().bold(), Stream::Stdout);
        writeln!(out, "\n{heading}\n\n{prompt}\n")?;
    }

    if !args.yes
        && !args.no_serve
        && has_spec
        && Confirm::new("Open in Workbench (ael serve)?")
            .with_default(has_embedded_ui())
            .with_render_config(render)
            .prompt()?
    {
        if let Some((url, serves_ui)) = running_http_server(&root) {
            if serves_ui {
                println!("Workbench is already running at {url}");
            } else {
                println!("AEL is serving its API at {url}. The Workbench page is unavailable.");
            }
            return Ok(ExitCode::SUCCESS);
        }
        run_daemon_blocking(DaemonRunConfig {
            root,
            workspaces: Vec::new(),
            http_addr: Some(SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_SERVE_PORT))),
            ui_dir: None,
            api_only: false,
            idle_secs: 0,
            tailscale: false,
            foreground: true,
        })?;
    }
    Ok(ExitCode::SUCCESS)
}

fn running_http_server(root: &Path) -> Option<(String, bool)> {
    let info = read_daemon_info(root)?;
    block_on(async {
        let live = DaemonClient::new(info.socket).health().await.ok()?;
        if live.root != root {
            return None;
        }
        let url = live.http_url?;
        let serves_ui = workbench_page_is_available(&url).await;
        Some((url, serves_ui))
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
        &format!("Step {step} · {title}"),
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
    let facets = [
        ("Intent", (155, 114, 224)),
        ("Architecture", (77, 144, 232)),
        ("Behavior", (45, 179, 134)),
        ("Reasoning", (214, 152, 46)),
    ];
    for (idx, (_, (r, g, b))) in facets.iter().enumerate() {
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
    writeln!(out)?;
    for (idx, (label, (r, g, b))) in facets.iter().enumerate() {
        let padded = if idx + 1 < facets.len() {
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
            "  2. Explain and choose agent skill and hook integrations"
        )?;
        writeln!(
            out,
            "  3. Preview every file change before writing anything"
        )?;
    } else {
        writeln!(out)?;
    }
    Ok(())
}

fn print_integration_guide(options: &[Integration]) -> io::Result<()> {
    print_step_heading(2, "Integrations")?;
    let mut out = io::stdout().lock();
    let dim = |text: &str| styled(text, Style::new().dimmed(), Stream::Stdout);
    let path = |text: &str| styled(text, Style::new().truecolor(77, 144, 232), Stream::Stdout);
    for (idx, integration) in options.iter().enumerate() {
        if idx > 0 {
            writeln!(out)?;
        }
        match integration {
            Integration::Skill => {
                let name = styled("Universal agent skill", Style::new().bold(), Stream::Stdout);
                writeln!(out, "  {name}")?;
                writeln!(
                    out,
                    "    {}  {}",
                    dim("File "),
                    path(".agents/skills/ael/SKILL.md")
                )?;
                writeln!(
                    out,
                    "    Teaches Codex, Cursor, OpenCode, and Pi to orient with `ael map`,"
                )?;
                writeln!(
                    out,
                    "    read `ael contract <file>` before edits, and verify with `ael check`."
                )?;
            }
            Integration::Claude => {
                let name = styled(
                    "Claude Code hooks and skill",
                    Style::new().bold(),
                    Stream::Stdout,
                );
                writeln!(out, "  {name}")?;
                writeln!(
                    out,
                    "    {}  {}{}{}",
                    dim("Files"),
                    path(".claude/settings.json"),
                    dim(", "),
                    path(".claude/skills/ael/SKILL.md")
                )?;
                writeln!(
                    out,
                    "    Hooks stay inactive until `.ael/**/*.k` is committed:"
                )?;
                writeln!(
                    out,
                    "      {}  Injects `ael map` when a session opens",
                    styled("SessionStart", Style::new().bold(), Stream::Stdout)
                )?;
                writeln!(
                    out,
                    "      {}   Runs `ael check` after edits; guards committed `.ael/`",
                    styled("PostToolUse", Style::new().bold(), Stream::Stdout)
                )?;
                writeln!(
                    out,
                    "      {}          Blocks finishing while AEL errors remain open",
                    styled("Stop", Style::new().bold(), Stream::Stdout)
                )?;
            }
            Integration::Git => {
                let name = styled("Git pre-commit hook", Style::new().bold(), Stream::Stdout);
                writeln!(out, "  {name}")?;
                writeln!(
                    out,
                    "    {}  {}",
                    dim("File "),
                    path(".git/hooks/pre-commit")
                )?;
                writeln!(
                    out,
                    "    Runs `ael check` on staged snapshots once `.ael/**/*.k` exists"
                )?;
                writeln!(out, "    while preserving any existing pre-commit hook.")?;
            }
        }
    }
    writeln!(out)?;
    Ok(())
}

fn confirm_planned_changes(
    root: &Path,
    plan: &SetupPlan,
    integrations: &[Integration],
    render: RenderConfig<'_>,
) -> Result<bool> {
    let previews = preview_integrations(root, integrations)?;
    let mut ael_files: Vec<(&'static str, Option<&'static str>)> = Vec::new();
    match plan {
        SetupPlan::Agent | SetupPlan::Greenfield { starter: false } => {
            ael_files.push((".ael/kcl.mod", None));
            ael_files.push((".ael/.gitignore", None));
            ael_files.push((".ael/.gen/", None));
        }
        SetupPlan::Greenfield { starter: true } => {
            ael_files.push((".ael/kcl.mod", None));
            ael_files.push((".ael/.gitignore", None));
            ael_files.push((".ael/.gen/", None));
            ael_files.push((".ael/system.k", Some(STARTER_SYSTEM_K)));
        }
        SetupPlan::Existing { .. } | SetupPlan::Skip => {}
    }

    let has_integration_writes = previews.iter().any(|p| p.action != "unchanged");
    if ael_files.is_empty() && !has_integration_writes {
        return Ok(true);
    }

    print_step_heading(3, "Planned changes")?;
    {
        let mut out = io::stdout().lock();
        for (path, content) in &ael_files {
            write_planned_header(&mut out, path, "create", false)?;
            if let Some(body) = content {
                write_preview_block(&mut out, body)?;
            }
        }
        if !ael_files.is_empty() && !previews.is_empty() {
            writeln!(out)?;
        }
        let mut shown_skill_path: Option<String> = None;
        for preview in &previews {
            write_integration_preview(&mut out, preview, &mut shown_skill_path)?;
        }
    }

    Ok(Confirm::new("Apply these changes?")
        .with_default(true)
        .with_help_message("Press Enter to apply, or n / Esc to cancel without writing")
        .with_render_config(render)
        .prompt()?)
}

fn write_planned_header(
    out: &mut impl io::Write,
    path: impl fmt::Display,
    action: &str,
    is_fragment: bool,
) -> io::Result<()> {
    let badge = match action {
        "create" | "created" => styled("create", Style::new().green(), Stream::Stdout),
        "update" | "updated" => styled("update", Style::new().yellow(), Stream::Stdout),
        other => styled(other, Style::new().dimmed(), Stream::Stdout),
    };
    let subject = styled(
        &path.to_string(),
        Style::new().truecolor(77, 144, 232).bold(),
        Stream::Stdout,
    );
    if is_fragment {
        let note = styled(
            "(entries to add)",
            Style::new().dimmed(),
            Stream::Stdout,
        );
        writeln!(out, "  [{badge}] {subject} {note}")
    } else {
        writeln!(out, "  [{badge}] {subject}")
    }
}

fn write_preview_block(out: &mut impl io::Write, body: &str) -> io::Result<()> {
    let border = styled("│", Style::new().dimmed(), Stream::Stdout);
    for line in body.lines() {
        let text = styled(line, Style::new().dimmed(), Stream::Stdout);
        writeln!(out, "    {border} {text}")?;
    }
    writeln!(out)?;
    Ok(())
}

fn write_integration_preview(
    out: &mut impl io::Write,
    preview: &IntegrationPreview,
    shown_skill_path: &mut Option<String>,
) -> io::Result<()> {
    let display = preview.path.display().to_string();
    let label = match preview.action {
        "created" => "create",
        "updated" => "update",
        other => other,
    };
    write_planned_header(out, &display, label, preview.is_fragment)?;
    let Some(content) = &preview.added_content else {
        return Ok(());
    };
    let is_skill = display.ends_with("/SKILL.md");
    if is_skill {
        if let Some(first) = shown_skill_path.as_deref() {
            let note = styled(
                &format!("(same content as {first})"),
                Style::new().dimmed(),
                Stream::Stdout,
            );
            writeln!(out, "    {note}\n")?;
            return Ok(());
        }
        *shown_skill_path = Some(display);
    }
    write_preview_block(out, content)
}

fn print_xray(summary: &ScanSummary, elapsed_ms: u128) {
    let quantity = |count, singular, plural| {
        let unit = if count == 1 { singular } else { plural };
        format!("{count} {unit}")
    };
    let heading = styled("X-ray", Style::new().bold(), Stream::Stdout);
    let elapsed = format!("({elapsed_ms} ms)");
    let elapsed = styled(&elapsed, Style::new().dimmed(), Stream::Stdout);
    println!(
        "{heading}  {}, {}, {}, {}, {} {elapsed}",
        quantity(summary.file_count, "file", "files"),
        quantity(summary.directory_count, "directory", "directories"),
        quantity(summary.language_count, "language", "languages"),
        quantity(summary.symbol_count, "indexed symbol", "indexed symbols"),
        quantity(
            summary.edge_count,
            "cross-directory import edge",
            "cross-directory import edges"
        ),
    );
    let remaining = summary.directory_count - summary.top_directories.len();
    if remaining > 0 {
        for (dir, count) in &summary.top_directories {
            let mut display = dir.chars().flat_map(char::escape_default);
            let name: String = display.by_ref().take(48).collect();
            let suffix = if display.next().is_some() { "..." } else { "" };
            println!("  {name}{suffix} ({})", quantity(*count, "file", "files"));
        }
        println!("  +{remaining} more directories. Run `ael scan` to inspect.");
    }
}

fn choose_spec(
    workspace: Workspace,
    args: &SetupArgs,
    render: RenderConfig<'_>,
) -> Result<SetupPlan> {
    let summary = match workspace {
        Workspace::Existing { has_spec } => {
            println!(".ael/ already present, skipping init.");
            return Ok(SetupPlan::Existing { has_spec });
        }
        Workspace::Fresh(summary) => summary,
    };
    let mode = if args.yes || args.mode != InitMode::Auto {
        args.mode.resolve(summary.file_count)
    } else {
        Select::new(
            "How should AEL start?",
            InitMode::choices(summary.file_count).to_vec(),
        )
        .with_help_message("Arrow keys to choose, Enter to continue")
        .with_render_config(render)
        .prompt()?
    };
    Ok(match mode {
        InitMode::Agent => SetupPlan::Agent,
        InitMode::Greenfield => SetupPlan::Greenfield {
            starter: args.yes
                || Confirm::new("Create a starter .ael/system.k?")
                    .with_default(true)
                    .with_render_config(render)
                    .prompt()?,
        },
        InitMode::Skip => SetupPlan::Skip,
        InitMode::Auto => unreachable!("setup mode has been resolved"),
    })
}

fn metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(entry) => Ok(Some(entry)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn existing_workspace(dir: &Path) -> Result<Option<bool>> {
    let Some(entry) = metadata(dir)? else {
        return Ok(None);
    };
    ensure!(
        entry.is_dir(),
        "{} must be a local directory",
        dir.display()
    );
    let has_spec = contains_spec(dir).with_context(|| format!("reading {}", dir.display()))?;
    Ok((has_spec || metadata(&dir.join("kcl.mod"))?.is_some()).then_some(has_spec))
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

fn choose_integrations(
    root: &Path,
    args: &SetupArgs,
    render: RenderConfig<'_>,
    has_spec: bool,
) -> Result<Vec<Integration>> {
    let defaults = args.hooks.defaults(root, has_spec);
    if args.yes || args.hooks != HookMode::Auto {
        return Ok(defaults);
    }
    let options = HookMode::available(root);
    print_integration_guide(&options)?;
    let selected: Vec<_> = options
        .iter()
        .enumerate()
        .filter_map(|(i, integration)| defaults.contains(integration).then_some(i))
        .collect();
    Ok(MultiSelect::new("Install agent integrations?", options)
        .with_default(&selected)
        .with_help_message("Space to toggle, Enter to preview changes")
        .with_render_config(render)
        .prompt()?)
}

fn execute_setup(root: &Path, plan: SetupPlan) -> Result<bool> {
    if matches!(plan, SetupPlan::Existing { .. } | SetupPlan::Skip) {
        return Ok(true);
    }
    with_setup_workspace(root, |out| initialize_setup(root, plan, out))
}

fn with_setup_workspace(
    root: &Path,
    initialize: impl FnOnce(&mut Vec<u8>) -> Result<bool>,
) -> Result<bool> {
    // Serialize setup invocations even when the user has already created an empty .ael directory.
    let repo_dir = fs::File::open(root)?;
    flock(&repo_dir, FlockOperation::LockExclusive)?;
    let dir = root.join(".ael");
    ensure!(
        existing_workspace(&dir)?.is_none(),
        ".ael/ appeared during setup; rerun the command"
    );
    let mut new_paths = Vec::new();
    for name in ["kcl.mod", ".gitignore", ".gen", "system.k", "ael.lock"] {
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
    if matches!(result, Ok(true)) {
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

fn initialize_setup(root: &Path, plan: SetupPlan, out: &mut impl io::Write) -> Result<bool> {
    let mut report = init_workspace_with_auto_ignores(root, None, &[], &[])?;
    let greenfield_starter = matches!(plan, SetupPlan::Greenfield { starter: true });
    if greenfield_starter {
        let path = SpecPath::parse("system.k")?;
        SpecDir::new(root).write_k(&path, STARTER_SYSTEM_K)?;
        report.created_files.push(root.join(path.display_path()));
    }

    for file in report.created_files {
        write_ok(
            out,
            file.strip_prefix(root).unwrap_or(&file).display(),
            "created",
        )?;
    }
    if !greenfield_starter {
        return Ok(true);
    }
    let mut engine = open_engine(root)?;
    let report = with_progress("Checking architecture...", || {
        engine.check(&CheckOptions::default())
    })?;
    if !report.passed() {
        print!("{}", report.render_text());
        return Ok(false);
    }
    write_ok(
        out,
        "ael check",
        format_args!("0 errors, {} warnings", report.warning_count()),
    )?;
    Ok(true)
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
            Ok(true)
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
    fn auto_mode_uses_source_count() {
        assert_eq!(InitMode::Auto.resolve(0), InitMode::Greenfield);
        assert_eq!(InitMode::Auto.resolve(2), InitMode::Agent);
        assert_eq!(InitMode::Skip.resolve(2), InitMode::Skip);
        assert_eq!(InitMode::Greenfield.resolve(2), InitMode::Greenfield);
        assert_eq!(InitMode::choices(0), [InitMode::Greenfield, InitMode::Skip]);
        assert_eq!(InitMode::choices(2), [InitMode::Agent, InitMode::Skip]);
    }

    #[test]
    fn integrations_follow_repository_cues() {
        use Integration::*;
        let repo = TestRepo::non_git();
        assert_eq!(HookMode::Auto.defaults(repo.root(), true), [Skill]);
        assert_eq!(HookMode::All.defaults(repo.root(), true), [Skill, Claude]);
        assert!(HookMode::None.defaults(repo.root(), true).is_empty());

        let repo = TestRepo::new();
        repo.write("CLAUDE.md", "Project instructions\n");
        assert_eq!(
            HookMode::Auto.defaults(repo.root(), true),
            [Skill, Claude, Git]
        );
        assert_eq!(
            HookMode::Auto.defaults(repo.root(), false),
            [Skill, Claude, Git]
        );
    }

    #[test]
    fn existing_ael_wins_over_explicit_modes() {
        let repo = TestRepo::non_git();
        repo.write(".ael/system.k", "An existing spec\n");
        assert!(matches!(
            Workspace::inspect(repo.root()).unwrap(),
            Workspace::Existing { has_spec: true }
        ));
    }
}
