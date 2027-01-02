//! SARIF 2.1.0 projection of the authoritative check report for code scanning.

use std::fmt::Write as _;
use std::path::Path;

use ael_model::{AgentDiagnostic, EntityKey, GoverningDecision, Rule, Severity};
use serde::Serialize;

use ael_engine::{CheckReport, FindingId};

#[derive(Serialize)]
struct SarifLog<'a> {
    #[serde(rename = "$schema")]
    schema: &'static str,
    version: &'static str,
    runs: [SarifRun<'a>; 1],
}

#[derive(Serialize)]
struct SarifRun<'a> {
    tool: SarifTool,
    results: Vec<SarifResult<'a>>,
}

#[derive(Serialize)]
struct SarifTool {
    driver: SarifDriver,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifDriver {
    name: &'static str,
    version: &'static str,
    information_uri: &'static str,
    rules: Vec<SarifRule>,
}

#[derive(Serialize)]
struct SarifText {
    text: String,
}

#[derive(Serialize)]
struct SarifTextRef<'a> {
    text: &'a str,
}

#[derive(Serialize)]
struct SarifDefaultConfiguration {
    level: Severity,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRule {
    id: &'static str,
    short_description: SarifTextRef<'static>,
    full_description: SarifText,
    default_configuration: SarifDefaultConfiguration,
    help: SarifText,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifFingerprints {
    primary_location_line_hash: String,
}

#[derive(Serialize)]
struct SarifProperties<'a> {
    entity: &'a Option<EntityKey>,
    fix_in_code: &'a str,
    escalate_hint: &'a str,
    doc: &'a str,
    governing_decisions: &'a [GoverningDecision],
}

#[derive(Serialize)]
struct SarifArtifactLocation {
    uri: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRegion {
    start_line: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifPhysicalLocation {
    artifact_location: SarifArtifactLocation,
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<SarifRegion>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifLocation {
    physical_location: SarifPhysicalLocation,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifResult<'a> {
    rule_id: &'static str,
    level: Severity,
    message: SarifText,
    partial_fingerprints: SarifFingerprints,
    properties: SarifProperties<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    locations: Option<[SarifLocation; 1]>,
}

fn build_check_sarif(report: &CheckReport) -> SarifLog<'_> {
    let rules = Rule::ALL.into_iter().map(render_rule).collect();
    let results = report.diagnostics().iter().map(render_result).collect();

    SarifLog {
        schema: "https://json.schemastore.org/sarif-2.1.0.json",
        version: "2.1.0",
        runs: [SarifRun {
            tool: SarifTool {
                driver: SarifDriver {
                    name: "ael",
                    version: env!("CARGO_PKG_VERSION"),
                    information_uri: "https://github.com/0xff-ai/ael",
                    rules,
                },
            },
            results,
        }],
    }
}

#[cfg(test)]
/// Render the check's emitted diagnostics and the live rule catalog as SARIF 2.1.0.
///
/// Source URIs are relative to the checkout root. Locations outside that root cannot be
/// resolved from a check report alone and are omitted.
#[must_use]
pub(crate) fn render_check_sarif(report: &CheckReport) -> serde_json::Value {
    serde_json::to_value(build_check_sarif(report)).expect("SARIF log is JSON-serializable")
}

/// Serialize the check's SARIF report, optionally with human-readable indentation.
///
/// # Errors
/// Returns any error from the JSON serializer.
pub(crate) fn render_check_sarif_string(
    report: &CheckReport,
    pretty: bool,
) -> serde_json::Result<String> {
    let sarif = build_check_sarif(report);
    if pretty {
        serde_json::to_string_pretty(&sarif)
    } else {
        serde_json::to_string(&sarif)
    }
}

fn render_rule(rule: Rule) -> SarifRule {
    let (fix, escalate) = rule.guidance();
    let help = format!("{fix}\n\n{escalate}");
    SarifRule {
        id: rule.as_str(),
        short_description: SarifTextRef {
            text: rule.statement(),
        },
        full_description: SarifText { text: help.clone() },
        default_configuration: SarifDefaultConfiguration {
            level: rule.default_severity(),
        },
        help: SarifText { text: help },
    }
}

fn render_result(diagnostic: &AgentDiagnostic) -> SarifResult<'_> {
    let locations = diagnostic
        .loc
        .as_ref()
        .and_then(|loc| artifact_uri(&loc.file).map(|uri| (uri, loc.line)))
        .map(|(uri, line)| {
            [SarifLocation {
                physical_location: SarifPhysicalLocation {
                    artifact_location: SarifArtifactLocation { uri },
                    region: (line > 0).then_some(SarifRegion { start_line: line }),
                },
            }]
        });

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

    SarifResult {
        rule_id: diagnostic.rule.as_str(),
        level: diagnostic.severity,
        message: SarifText { text: message },
        partial_fingerprints: SarifFingerprints {
            primary_location_line_hash: fingerprint,
        },
        properties: SarifProperties {
            entity: &diagnostic.entity,
            fix_in_code: &diagnostic.fix_in_code,
            escalate_hint: &diagnostic.escalate_hint,
            doc: &diagnostic.doc,
            governing_decisions: &diagnostic.governing_decisions,
        },
        locations,
    }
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
