//! Pack-agnostic query Markdown formatting over [`ael_model::QueryReport`].

use std::fmt::Write as _;

use ael_model::{QueryRecord, QueryReport, QuerySchemaSummary, QueryViewSummary};
use serde_json::Value;

use crate::render::md_cell;

/// Render available queryable schemas and compile-cached views as compact Markdown.
#[must_use]
pub fn render_schemas_and_views_markdown(
    schemas: &[QuerySchemaSummary],
    views: &[QueryViewSummary],
) -> String {
    let mut out = render_schemas_markdown(schemas);
    if !views.is_empty() {
        out.push_str("\n## Cached views\n\n| View | Count | Description |\n| --- | --- | --- |\n");
        for view in views {
            let _ = writeln!(
                out,
                "| `{}` | {} | {} |",
                md_cell(&view.name),
                view.count,
                md_cell(view.description.as_deref().unwrap_or(""))
            );
        }
        out.push_str(
            "\nRun `ael query --view <name> [--where field=val] [--target entity] [--jsonl]`.\n",
        );
    }
    out
}

/// Render available queryable schemas and their record counts as compact Markdown.
#[must_use]
fn render_schemas_markdown(schemas: &[QuerySchemaSummary]) -> String {
    if schemas.is_empty() {
        return "_No entities or pack records found._\n".to_owned();
    }
    let mut out = String::from("# Queryable schemas\n\n| Schema | Count |\n| --- | --- |\n");
    for entry in schemas {
        let _ = writeln!(out, "| `{}` | {} |", md_cell(&entry.schema), entry.count);
    }
    out.push_str("\nRun `ael query <schema> [--where field=val] [--target entity] [--jsonl]`.\n");
    out
}

/// Render a [`QueryReport`] as compact Markdown.
#[must_use]
pub fn render_query_markdown(report: &QueryReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Query: `{}` ({})\n", report.schema, report.total);
    if report.records.is_empty() {
        out.push_str("_No matching records._\n");
        return out;
    }

    for record in &report.records {
        let _ = writeln!(out, "- {}", format_query_record_line(record));
    }
    out
}

/// Format a single [`QueryRecord`] (or [`ael_model::PackRecord`]) into a concise one-line summary
/// without hardcoding pack-specific schemas.
#[must_use]
fn format_query_record_line(record: &QueryRecord) -> String {
    format_record_summary(
        record.id.as_deref(),
        &record.schema,
        &record.base_schema,
        &record.refs,
        &record.fields,
        record.loc.as_ref(),
    )
}

/// Generic one-line summary for any [`ael_model::PackRecord`] used by `ael query` and `ael inspect`.
#[must_use]
pub fn format_pack_record_line(record: &ael_model::PackRecord) -> String {
    format_record_summary(
        record.id.as_deref(),
        &record.schema,
        &record.base_schema,
        &record.refs,
        &record.fields,
        record.loc.as_ref(),
    )
}

fn format_record_summary(
    id: Option<&str>,
    schema: &str,
    base_schema: &str,
    refs: &std::collections::BTreeMap<String, Vec<ael_model::EntityKey>>,
    fields: &std::collections::BTreeMap<String, Value>,
    loc: Option<&ael_model::SourceLoc>,
) -> String {
    let label = id
        .map(|slug| format!("`{slug}`"))
        .or_else(|| {
            refs.values()
                .next()
                .and_then(|keys| keys.first())
                .map(|k| format!("`{k}`"))
        })
        .unwrap_or_else(|| format!("`{schema}`"));

    let mut badges: Vec<String> = Vec::new();
    if schema != base_schema {
        badges.push(schema.to_owned());
    }
    // Surface compact, high-signal scalar tags first (e.g., priority/status/kind/privilege/area)
    // without hardcoding any pack type.
    for key in [
        "priority",
        "status",
        "kind",
        "area",
        "privilege",
        "integrity",
        "confidentiality",
        "category",
        "target_window",
    ] {
        if let Some(short) = fields.get(key).and_then(compact_scalar) {
            badges.push(format!("{key}={short}"));
        }
    }
    if let Some(ms) = fields
        .get("milestone")
        .and_then(|m| m.get("id"))
        .and_then(Value::as_str)
    {
        badges.push(format!("milestone={ms}"));
    }

    let mut line = label;
    if !badges.is_empty() {
        let _ = write!(line, " [{}]", badges.join(", "));
    }

    if let Some(title) = ["title", "statement"]
        .into_iter()
        .filter_map(|key| fields.get(key)?.as_str())
        .find(|s| !s.is_empty())
    {
        let _ = write!(line, " — {title}");
    }

    if let Some(loc) = loc {
        let _ = write!(line, " (`{}:{}`)", loc.file.display(), loc.line);
    }
    line
}

fn compact_scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.is_empty() && s.len() <= 32 => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
