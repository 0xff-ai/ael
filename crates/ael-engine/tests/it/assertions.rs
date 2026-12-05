//! Stable diagnostic assertion helpers bound via `impl.file(...)` in `.ael/system.k`
//! so weakening assertion primitives fails `drift/verifier-modified`.

use std::fmt::Debug;

use ael_model::{AgentDiagnostic, Diagnostic, Rule, Severity};

pub trait DiagLike: Debug {
    fn rule(&self) -> Rule;
    fn severity(&self) -> Severity;
    fn message(&self) -> &str;
}

impl DiagLike for Diagnostic {
    fn rule(&self) -> Rule {
        self.rule
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> &str {
        &self.message
    }
}

impl DiagLike for AgentDiagnostic {
    fn rule(&self) -> Rule {
        self.rule
    }
    fn severity(&self) -> Severity {
        self.severity
    }
    fn message(&self) -> &str {
        &self.message
    }
}

pub fn assert_diag<D: DiagLike>(
    diags: &[D],
    rule: Rule,
    severity: Option<Severity>,
    needle: &str,
    ctx: &str,
) {
    assert!(
        diags.iter().any(|d| {
            d.rule() == rule
                && severity.is_none_or(|s| d.severity() == s)
                && (needle.is_empty() || d.message().contains(needle))
        }),
        "{ctx}: expected {rule:?} (sev={severity:?}, needle={needle:?}), got: {diags:?}"
    );
}

pub fn assert_no_rule<D: DiagLike>(diags: &[D], rule: Rule, ctx: &str) {
    assert!(
        !diags.iter().any(|d| d.rule() == rule),
        "{ctx}: unexpected {rule:?}, got: {diags:?}"
    );
}
