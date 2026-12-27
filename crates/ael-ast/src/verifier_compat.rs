//! Language-provided assessment of whether a change to a bound test weakens what it checks.

use serde::{Deserialize, Serialize};

/// The one reason of a change that leaves every check of the verifier as it was.
pub const SETUP_ONLY: &str = "message, formatting, or setup-only change";

/// Effect of a verifier change on what the test checks, ordered from least to most severe.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum VerifierClass {
    /// The test checks at least what it checked before.
    Neutral,
    /// The test checks less than before.
    Weakening,
}

impl std::fmt::Display for VerifierClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Neutral => "neutral",
            Self::Weakening => "weakening",
        })
    }
}

/// Classification of a verifier change with the reasons behind it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct VerifierChange {
    pub class: VerifierClass,
    pub reasons: Vec<String>,
}

impl VerifierChange {
    /// Whether the checks, markers and cases are the ones the verifier had before.
    pub fn is_setup_only(&self) -> bool {
        self.class == VerifierClass::Neutral && self.reasons == [SETUP_ONLY]
    }
}

impl std::fmt::Display for VerifierChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.class, self.reasons.join("; "))
    }
}
