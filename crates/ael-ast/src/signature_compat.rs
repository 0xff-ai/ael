//! Language-provided assessment of how a signature change affects callers.

use serde::{Deserialize, Serialize};

/// Effect of a signature change on existing callers, ordered from least to most severe.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CompatClass {
    /// Every call accepted before is still accepted.
    Compatible,
    /// Callers may be affected in a way a person has to judge.
    Review,
    /// Some call accepted before now fails.
    Breaking,
}

impl std::fmt::Display for CompatClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Compatible => "compatible",
            Self::Review => "needs review",
            Self::Breaking => "breaking",
        })
    }
}

/// Classification of a signature change with the reasons behind it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[schemars(rename = "PinnedChangeCompat")]
pub struct SignatureCompat {
    pub class: CompatClass,
    pub reasons: Vec<String>,
}

impl std::fmt::Display for SignatureCompat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: ", self.class)?;
        if self.reasons.is_empty() {
            return f.write_str("the call contract is unchanged");
        }
        f.write_str(&self.reasons.join("; "))
    }
}
