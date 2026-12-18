use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

/// Lifecycle maturity for compiled-in AEL features (languages and packs).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, strum::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Maturity {
    /// Under development.
    Experimental,
    /// Available for evaluation.
    Preview,
    /// Supported for regular use.
    Stable,
    /// Scheduled for removal.
    Deprecated,
}

/// Catalog namespace of a compiled-in feature.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, strum::Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum FeatureKind {
    /// Source language adapter.
    Language,
    /// Schema pack.
    Pack,
}

/// Compiled-in feature gate parsed from `[ael] experimental = [...]` in `.ael/kcl.mod`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub enum FeatureGate {
    /// Language identifier resolved by the engine.
    Lang(String),
}

impl FromStr for FeatureGate {
    type Err = String;
    fn from_str(raw: &str) -> Result<Self, String> {
        match raw.split_once(':') {
            Some(("lang", id))
                if id.starts_with(|c: char| c.is_ascii_lowercase())
                    && id
                        .bytes()
                        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-')) =>
            {
                Ok(Self::Lang(id.to_owned()))
            }
            Some(("pack", _)) => Err(format!(
                "unknown experimental pack `{raw}`: available gates: none"
            )),
            _ => Err(format!(
                "invalid experimental gate `{raw}`: expected `lang:<id>` or `pack:<id>`"
            )),
        }
    }
}

impl TryFrom<String> for FeatureGate {
    type Error = String;
    fn try_from(raw: String) -> Result<Self, String> {
        raw.parse()
    }
}

impl fmt::Display for FeatureGate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lang(id) => write!(f, "lang:{id}"),
        }
    }
}

impl From<FeatureGate> for String {
    fn from(gate: FeatureGate) -> Self {
        gate.to_string()
    }
}

/// Metadata for one compiled-in feature reported by `ael features`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FeatureSpec {
    /// Canonical identifier including the namespace.
    pub id: String,
    /// Feature namespace.
    pub kind: FeatureKind,
    /// Human-readable name.
    pub display_name: String,
    /// Current lifecycle stage.
    pub maturity: Maturity,
    /// Whether enabled without a workspace.
    pub default_enabled: bool,
    /// Effective state in the selected workspace.
    pub enabled: bool,
}
