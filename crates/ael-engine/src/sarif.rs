//! SARIF 2.1.0 projection of the authoritative check report for code scanning.

use std::fmt::Write as _;
use std::path::Path;

use ael_model::{AgentDiagnostic, Rule};
use serde_json::{Value, json};

use crate::{CheckReport, FindingId};

/// Render the check's emitted diagnostics and the live rule catalog as SARIF 2.1.0.
///
/// Source URIs are relative to the checkout root. Locations outside that root cannot be
/// resolved from a check report alone and are omitted.
#[must_use]
pub fn render_check_sarif(report: &CheckReport) -> Value {
    let rules: Vec<_> = Rule::ALL.into_iter().map(render_rule).collect();
    let results: Vec<_> = report.diagnostics().iter().map(render_result).collect();

    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "ael",
                    "version": env!("CARGO_PKG_VERSION"),
                    "informationUri": "https://github.com/0xff-ai/ael",
                    "rules": rules,
                },
            },
            "results": results,
        }],
    })
}

/// Serialize the check's SARIF report, optionally with human-readable indentation.
///
/// # Errors
/// Returns any error from the JSON serializer.
pub fn render_check_sarif_string(report: &CheckReport, pretty: bool) -> serde_json::Result<String> {
    let sarif = render_check_sarif(report);
    if pretty {
        serde_json::to_string_pretty(&sarif)
    } else {
        serde_json::to_string(&sarif)
    }
}

fn render_rule(rule: Rule) -> Value {
    let (fix, escalate) = rule.guidance();
    let help = format!("{fix}\n\n{escalate}");
    json!({
        "id": rule.as_str(),
        "shortDescription": { "text": rule.statement() },
        "fullDescription": { "text": help },
        "defaultConfiguration": { "level": rule.default_severity() },
        "help": { "text": help },
    })
}

fn render_result(diagnostic: &AgentDiagnostic) -> Value {
    let location = diagnostic
        .loc
        .as_ref()
        .and_then(|loc| artifact_uri(&loc.file).map(|uri| (uri, loc.line)));
    let rule_id = diagnostic.rule.as_str();

    let identity = serde_json::to_vec(&FindingId::of(diagnostic))
        .expect("diagnostic identity is JSON-serializable");
    let fingerprint = blake3::hash(&identity).to_hex().to_string();

    let mut message = diagnostic.message.clone();
    if !diagnostic.fix_in_code.is_empty() {
        let _ = write!(message, "\n\nFix in code: {}", diagnostic.fix_in_code);
    }
    for decision in &diagnostic.governing_decisions {
        if !decision.rationale.is_empty() {
            let _ = write!(
                message,
                "\n\nDecision {}: {}",
                decision.key, decision.rationale
            );
        }
    }

    let mut result = json!({
        "ruleId": rule_id,
        "level": diagnostic.severity,
        "message": { "text": message },
        "partialFingerprints": { "primaryLocationLineHash": fingerprint },
        "properties": {
            "entity": diagnostic.entity,
            "fix_in_code": diagnostic.fix_in_code,
            "escalate_hint": diagnostic.escalate_hint,
            "doc": diagnostic.doc,
            "governing_decisions": diagnostic.governing_decisions,
        },
    });
    if let Some((uri, line)) = location {
        let mut physical = json!({ "artifactLocation": { "uri": uri } });
        if line > 0 {
            physical["region"] = json!({ "startLine": line });
        }
        result["locations"] = json!([{ "physicalLocation": physical }]);
    }
    result
}

fn artifact_uri(path: &Path) -> Option<String> {
    let path = path.as_os_str().as_encoded_bytes();
    if matches!(path.first(), Some(b'/' | b'\\')) {
        return None;
    }

    let mut uri = String::new();
    for segment in path
        .split(|byte| matches!(byte, b'/' | b'\\'))
        .filter(|segment| !matches!(*segment, b"" | b"."))
    {
        if segment == b".." {
            return None;
        }
        if uri.is_empty() {
            if matches!(segment, [drive, b':', ..] if drive.is_ascii_alphabetic())
                || segment.eq_ignore_ascii_case(b"file:")
            {
                return None;
            }
        } else {
            uri.push('/');
        }

        for &byte in segment {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                uri.push(char::from(byte));
            } else {
                let _ = write!(uri, "%{byte:02X}");
            }
        }
    }
    (!uri.is_empty()).then_some(uri)
}
