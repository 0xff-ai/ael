//! Project skills are independent of hook configuration, including global Claude settings.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Result;
use strum::{IntoStaticStr, VariantArray};

use crate::install::{
    Change, ConfigEntry, ConfigFile, FileContents, apply_changes, managed_digest,
};

#[derive(clap::Subcommand)]
pub(crate) enum Command {
    /// List the available agent workflows.
    List,
    /// Print the complete embedded SKILL.md.
    Show { kind: SkillKind },
    /// Install or refresh all skills in this project.
    ///
    /// Installed SKILL.md files include an AEL-managed digest comment so later refreshes and
    /// `ael skill uninstall` leave user-edited files intact.
    Install {
        /// Include Claude Code even without project configuration.
        #[arg(long)]
        all: bool,
        /// Preview changes without writing files.
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove unchanged AEL-managed skills from both project directories.
    Uninstall {
        /// Preview changes without writing files.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum, VariantArray, IntoStaticStr)]
#[strum(prefix = "ael-", serialize_all = "lowercase")]
pub(crate) enum SkillKind {
    #[value(name = "ael-understand", alias = "understand")]
    Understand,
    #[value(name = "ael-init", alias = "init")]
    Init,
    #[value(name = "ael-edit", alias = "edit")]
    Edit,
    #[value(name = "ael-code", alias = "code")]
    Code,
}

impl SkillKind {
    fn including_legacy() -> impl Iterator<Item = Option<Self>> {
        Self::VARIANTS.iter().copied().map(Some).chain([None])
    }

    pub(crate) fn name(self) -> &'static str {
        self.into()
    }

    fn source(self) -> &'static str {
        match self {
            Self::Understand => include_str!("../../../../skills/ael-understand/SKILL.md"),
            Self::Init => include_str!("../../../../skills/ael-init/SKILL.md"),
            Self::Edit => include_str!("../../../../skills/ael-edit/SKILL.md"),
            Self::Code => include_str!("../../../../skills/ael-code/SKILL.md"),
        }
    }
}

impl Command {
    pub(crate) fn run(self, root: &Path, out: &mut impl Write) -> Result<()> {
        let (plan, dry_run) = match self {
            Self::List => {
                for &kind in SkillKind::VARIANTS {
                    let summary = kind
                        .source()
                        .lines()
                        .find_map(|line| line.strip_prefix("description: "))
                        .expect("skill description");
                    writeln!(out, "{}  {summary}", kind.name())?;
                }
                return Ok(());
            }
            Self::Show { kind } => return Ok(out.write_all(kind.source().as_bytes())?),
            Self::Install { all, dry_run } => {
                let root = root.canonicalize()?;
                let mut plan = SkillPlan::install(&root, all)?;
                if !all && !has_claude_cue(&root) {
                    plan.notes.push(
                        "Skipped .claude/skills/ (no CLAUDE.md or .claude/ found); pass --all to include Claude Code."
                            .to_owned(),
                    );
                }
                (plan, dry_run)
            }
            Self::Uninstall { dry_run } => (SkillPlan::uninstall(&root.canonicalize()?)?, dry_run),
        };
        for note in &plan.notes {
            writeln!(out, "{note}")?;
        }
        if !dry_run {
            apply_changes(&plan.changes)?;
        }
        for change in plan.changes {
            change.report(out, dry_run)?;
        }
        Ok(())
    }
}

pub(crate) const CLAUDE_CUES: &[&str] = &["CLAUDE.md", ".claude"];

pub(crate) fn has_claude_cue(root: &Path) -> bool {
    CLAUDE_CUES
        .iter()
        .any(|cue| root.join(cue).symlink_metadata().is_ok())
}

#[derive(Clone, Copy)]
pub(crate) enum SkillDestination {
    Agents,
    ClaudeCode,
}

impl fmt::Display for SkillDestination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Agents => "Shared (.agents/skills: Codex, Cursor, OpenCode, Pi, etc.)",
            Self::ClaudeCode => "Claude Code (.claude/skills)",
        })
    }
}

impl SkillDestination {
    pub(crate) fn selected(root: &Path, all: bool) -> &'static [Self] {
        if all || has_claude_cue(root) {
            &[Self::Agents, Self::ClaudeCode]
        } else {
            &[Self::Agents]
        }
    }

    fn path(self, name: &str) -> PathBuf {
        let dir = match self {
            Self::Agents => ".agents",
            Self::ClaudeCode => ".claude",
        };
        Path::new(dir).join("skills").join(name).join("SKILL.md")
    }

    fn read(self, root: &Path, name: &str) -> Result<ConfigFile> {
        ConfigFile::read_project(root, root.join(self.path(name)), false)
    }
}

fn global_legacy() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    Some(PathBuf::from(home).join(SkillDestination::ClaudeCode.path("ael")))
}

const MARK: &str = "\n<!-- ael-managed-skill: ";

fn marked(body: &str) -> String {
    let digest = managed_digest("claude-code-skill", body);
    format!("{body}{MARK}{digest} -->\n")
}

#[derive(PartialEq, Eq, IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
enum SkillState {
    Missing,
    Current,
    Stale,
    Modified,
    #[strum(serialize = "externally managed")]
    External,
}

impl SkillState {
    fn inspect(file: &ConfigFile, kind: Option<SkillKind>) -> Self {
        let Some(entry) = &file.entry else {
            return Self::Missing;
        };
        let ConfigEntry::Regular(contents) = entry else {
            return Self::External;
        };
        // A project rooted at HOME (or a linked skill directory) can alias the global copy.
        if let Some(global) = global_legacy()
            && let Ok(path) = global.canonicalize()
            && path == file.destination
        {
            return Self::External;
        }
        let Ok(text) = std::str::from_utf8(&contents.bytes) else {
            return Self::Modified;
        };
        let Some((body, _)) = text.rsplit_once(MARK) else {
            return Self::External;
        };
        if marked(body) != text {
            Self::Modified
        } else if kind.is_some_and(|kind| kind.source() == body) {
            Self::Current
        } else {
            Self::Stale
        }
    }

    fn label(&self) -> &'static str {
        self.into()
    }

    fn conflict(&self) -> bool {
        matches!(self, Self::Modified | Self::External)
    }
}

#[derive(Default)]
pub(crate) struct SkillPlan {
    pub(crate) changes: Vec<Change>,
    pub(crate) notes: Vec<String>,
}

impl SkillPlan {
    fn retain(&mut self, file: &ConfigFile, state: &SkillState) {
        self.notes.push(format!(
            "{} is {}; leaving it intact",
            file.path.display(),
            state.label()
        ));
    }

    pub(crate) fn install(root: &Path, all: bool) -> Result<Self> {
        Self::install_to(root, SkillDestination::selected(root, all))
    }

    pub(crate) fn install_to(root: &Path, destinations: &[SkillDestination]) -> Result<Self> {
        let mut plan = Self::default();
        let mut removals = Vec::new();
        for &dest in destinations {
            let mut complete = true;
            for &kind in SkillKind::VARIANTS {
                let file = dest.read(root, kind.name())?;
                let state = SkillState::inspect(&file, Some(kind));
                if state.conflict() {
                    plan.retain(&file, &state);
                    complete = false;
                    continue;
                }
                let next = Some(ConfigEntry::Regular(FileContents {
                    bytes: marked(kind.source()).into_bytes(),
                    mode: file.mode(0o644),
                }));
                plan.changes.push(Change { file, next });
            }
            let file = dest.read(root, "ael")?;
            match SkillState::inspect(&file, None) {
                SkillState::Missing => {}
                SkillState::Stale if complete => removals.push(Change { file, next: None }),
                SkillState::Stale => plan.notes.push(format!(
                    "Legacy {} retained because a replacement conflicts",
                    file.path.display()
                )),
                state => plan.retain(&file, &state),
            }
        }
        // A failed write must leave the previous workflow available.
        plan.changes.extend(removals);
        Ok(plan)
    }

    fn uninstall(root: &Path) -> Result<Self> {
        let mut plan = Self::default();
        for &dest in SkillDestination::selected(root, true) {
            for kind in SkillKind::including_legacy() {
                let file = dest.read(root, kind.map_or("ael", SkillKind::name))?;
                match SkillState::inspect(&file, kind) {
                    SkillState::Missing => {}
                    SkillState::Current | SkillState::Stale => {
                        plan.changes.push(Change { file, next: None })
                    }
                    state => plan.retain(&file, &state),
                }
            }
        }
        Ok(plan)
    }
}

/// Return individual findings so one unreadable path cannot hide other installations.
pub(crate) fn issues(root: &Path) -> Vec<String> {
    let mut issues = Vec::new();
    for &dest in SkillDestination::selected(root, false) {
        for kind in SkillKind::including_legacy() {
            let name = kind.map_or("ael", SkillKind::name);
            let file = match dest.read(root, name) {
                Ok(file) => file,
                Err(err) => {
                    issues.push(format!("{err:#}"));
                    continue;
                }
            };
            let state = SkillState::inspect(&file, kind);
            let path = dest.path(name);
            if kind.is_none() {
                if state != SkillState::Missing {
                    issues.push(format!("legacy {} ({})", path.display(), state.label()));
                }
            } else if state != SkillState::Current {
                issues.push(format!("{} {}", path.display(), state.label()));
            }
        }
    }
    if let Some(path) = global_legacy() {
        match ConfigFile::read_local(path) {
            Ok(file) if file.entry.is_some() => issues.push(format!(
                "legacy global {}: install project skills with `ael skill install --all`, \
                 then review and remove the global copy manually",
                file.path.display()
            )),
            Err(err) => issues.push(format!("{err:#}")),
            _ => {}
        }
    }
    issues
}
