//! Spec-only views bypass the live daemon, Git comparison and implementation checks.
use super::{OutputArgs, exit_from_bool, write_json};
use ael_engine::{MapReport, project};
use ael_model::{EntityChange, Severity, views::MapLockStatus};
use anyhow::Result;
use serde_json::json;
use std::{io::Write, path::Path, process::ExitCode};

fn heading(out: &mut impl Write, selected: &[String]) -> Result<()> {
    writeln!(
        out,
        "RFC projection {} (structural only, code and locks unchecked)\n",
        selected.join(", ")
    )?;
    Ok(())
}

pub(super) fn map(
    root: &Path,
    with: &[String],
    output: OutputArgs,
    out: &mut impl Write,
) -> Result<ExitCode> {
    let view = project(root, with)?;
    let lock = match root.join(".ael/ael.lock").try_exists() {
        Ok(true) => MapLockStatus::Present,
        Ok(false) => MapLockStatus::Missing,
        Err(_) => MapLockStatus::Unreadable,
    };
    let report = MapReport::from_workspace(&view.workspace, lock);
    if output.json {
        write_json(
            out,
            &json!({"projection":view.selected,"map":report}),
            output.pretty,
        )?;
    } else {
        heading(out, &view.selected)?;
        write!(out, "{}", super::render::map(&report))?;
    }
    Ok(ExitCode::SUCCESS)
}

pub(super) fn diff(
    root: &Path,
    with: &[String],
    json: bool,
    fail: bool,
    out: &mut impl Write,
) -> Result<ExitCode> {
    let view = project(root, with)?;
    if json {
        write_json(
            out,
            &json!({"projection":view.selected,"diff":view.diff}),
            true,
        )?;
    } else {
        heading(out, &view.selected)?;
        for change in &view.diff.changes {
            match change {
                EntityChange::Added { key, title, .. } => writeln!(out, "+ {key}  {title}")?,
                EntityChange::Removed { key, title, .. } => writeln!(out, "- {key}  {title}")?,
                EntityChange::RenamedEntity { key, from_key, .. } => {
                    writeln!(out, "~ {from_key} → {key}")?
                }
                EntityChange::Amended { key, fields, .. } => {
                    for f in fields {
                        writeln!(
                            out,
                            "~ {key}.{}  {} → {}",
                            f.field,
                            f.before.as_ref().unwrap_or(&serde_json::Value::Null),
                            f.after.as_ref().unwrap_or(&serde_json::Value::Null)
                        )?;
                    }
                }
            }
        }
        writeln!(
            out,
            "{} changes, {} structural breaks",
            view.diff.changes.len(),
            view.diff.breaking_changes.len()
        )?;
    }
    Ok(exit_from_bool(
        !fail || view.diff.breaking_changes.is_empty(),
    ))
}

pub(super) fn check(
    root: &Path,
    with: &[String],
    json: bool,
    pretty: bool,
    out: &mut impl Write,
) -> Result<ExitCode> {
    let view = project(root, with)?;
    let mut findings = view.workspace.validate_changes();
    findings.extend(view.workspace.graph.diagnostics);
    let ok = !findings.iter().any(|d| d.severity == Severity::Error);
    if json {
        write_json(
            out,
            &json!({"projection":view.selected,"structural_only":true,"ok":ok,"diagnostics":findings}),
            pretty,
        )?;
    } else {
        heading(out, &view.selected)?;
        for d in &findings {
            writeln!(out, "{:?} [{}] {}", d.severity, d.rule, d.message)?;
        }
        writeln!(
            out,
            "Structural check {}",
            if ok { "passed" } else { "failed" }
        )?;
    }
    Ok(exit_from_bool(ok))
}
