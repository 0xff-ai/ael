pub use crate::core::Impact;
use crate::model::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Production,
    VerificationOnly,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileFlags(u8);
impl FileFlags {
    pub const EMPTY: Self = Self(0);
    pub const GENERATED: Self = Self(1);
    pub const TEST: Self = Self(2);
    pub const DECLARATION: Self = Self(4);
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LookupMode {
    #[default]
    Value,
    Type,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChange {
    Added,
    Removed,
    Modified,
    Retiered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeStatus {
    Enumerated,
    ProbeOnly,
    Absent,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolutionIssue {
    Truncated,
    Ambiguous { candidates: Vec<String> },
    ClaimedLocalMiss { mapping: Option<MappingProvenance> },
    Unresolved { hint: Option<SourceRootHint> },
    Unsupported,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ResolutionOutcome {
    pub resolution: ImportResolution,
    pub issues: Vec<ResolutionIssue>,
}

impl ResolutionOutcome {
    pub fn unresolved() -> Self {
        Self {
            resolution: ImportResolution::default(),
            issues: vec![ResolutionIssue::Unresolved { hint: None }],
        }
    }

    pub fn ambiguous(candidates: Vec<String>) -> Self {
        Self {
            resolution: ImportResolution::default(),
            issues: vec![ResolutionIssue::Ambiguous { candidates }],
        }
    }
}

impl From<ImportResolution> for ResolutionOutcome {
    fn from(resolution: ImportResolution) -> Self {
        Self {
            resolution,
            issues: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowerIssue {
    pub file: RepoPath,
    pub message: String,
}
