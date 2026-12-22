//! Advisory discrepancies between a draft and the repository.
mod boundaries;
mod obligations;
mod symbols;

use crate::{
    GitRev,
    bound::BoundWorkspace,
    error::{EngineError, EngineResult},
    fidelity::IndexFidelity,
};
use ael_ast::IndexConfig;
use ael_model::{EntityKey, Graph, Pinfile};
pub use boundaries::BoundaryFinding;
pub(crate) use obligations::collect_obligations;
pub use obligations::{
    EvidencePrecision, ObligationCodeAnchor, ObligationStatus, ObligationVerifierKind,
    ObligationVerifierRow,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
pub use symbols::SymbolFinding;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChallengeOptions {
    pub symbols: bool,
    pub boundaries: bool,
    pub evidence: bool,
    pub components: Vec<String>,
    pub changed: bool,
    pub base: Option<GitRev>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Findings<T> {
    pub total: usize,
    pub items: Vec<T>,
}

impl<T> From<Vec<T>> for Findings<T> {
    fn from(items: Vec<T>) -> Self {
        Self {
            total: items.len(),
            items,
        }
    }
}

pub(crate) struct Changes {
    pub files: BTreeSet<String>,
    pub entities: BTreeSet<EntityKey>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct ChallengeReport {
    pub empty_spec: bool,
    pub fidelity: Option<IndexFidelity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbols: Option<Findings<SymbolFinding>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boundaries: Option<Findings<BoundaryFinding>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Findings<EvidenceFinding>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EvidenceFinding {
    pub entity: EntityKey,
    pub reason: String,
    pub code_anchors: Vec<ObligationCodeAnchor>,
    pub verifiers: Vec<ObligationVerifierRow>,
}

impl ChallengeOptions {
    pub(crate) fn build(
        &self,
        bound: &BoundWorkspace<'_>,
        config: &IndexConfig,
        pin: Option<&Pinfile>,
        changes: Option<&Changes>,
    ) -> EngineResult<ChallengeReport> {
        let graph = bound.graph();
        let mut focus = BTreeSet::new();
        for raw in &self.components {
            let id = raw.strip_prefix("component.").unwrap_or(raw);
            if !graph
                .entities
                .iter()
                .any(|(key, e)| key.id.as_str() == id && e.as_component().is_some())
            {
                return Err(EngineError::InvalidInput(format!(
                    "unknown --component {raw}"
                )));
            }
            focus.insert(id.to_owned());
        }
        let all = !(self.symbols || self.boundaries || self.evidence);
        let symbols = (all || self.symbols)
            .then(|| symbols::collect(bound, &config.exclude, &focus, changes).into());
        let boundaries = if all || self.boundaries {
            Some(boundaries::collect(bound, config, &focus, changes)?.into())
        } else {
            None
        };
        let evidence = (all || self.evidence).then(|| {
            collect_obligations(bound, pin, &focus, changes.map(|c| &c.entities))
                .into_iter()
                .filter_map(EvidenceFinding::from_obligation)
                .collect::<Vec<_>>()
                .into()
        });
        Ok(ChallengeReport {
            empty_spec: graph.entities.is_empty(),
            fidelity: None,
            symbols,
            boundaries,
            evidence,
        })
    }
}

impl EvidenceFinding {
    fn from_obligation(row: obligations::ObligationRow) -> Option<Self> {
        let reason = match row.status {
            ObligationStatus::Broken => row.status_note,
            _ if row.evidence_precision == EvidencePrecision::BroadOnly => {
                // A purposed whole-file verifier can be the narrowest available non-AST anchor.
                if row.verifiers.iter().all(|v| {
                    v.verifier_kind == ObligationVerifierKind::File
                        && v.purpose.as_deref().is_some_and(|p| !p.trim().is_empty())
                        && v.file.as_ref().is_some_and(|f| {
                            ael_langs::builtins()
                                .language_for_path(Path::new(f))
                                .is_none()
                        })
                }) {
                    return None;
                }
                if row.status == ObligationStatus::BroadOnly {
                    row.status_note
                } else {
                    "only whole-file, helper or non-callable anchors"
                }
            }
            ObligationStatus::Missing
                if row.entity.kind == ael_model::EntityKind::Operation
                    || (row.verifiers.is_empty() && row.gap_count == 0) =>
            {
                row.status_note
            }
            _ => return None,
        };
        Some(Self {
            entity: row.entity,
            reason: reason.into(),
            code_anchors: row.code_anchors,
            verifiers: row.verifiers,
        })
    }
}

fn focused_subjects<'a>(graph: &'a Graph, focus: &BTreeSet<String>) -> BTreeSet<&'a EntityKey> {
    if focus.is_empty() {
        graph.entities.keys().collect()
    } else {
        graph.applicable_subjects(graph.entities.keys().filter(|key| {
            graph
                .owning_component(key)
                .is_some_and(|owner| focus.contains(owner.id.as_str()))
        }))
    }
}

#[cfg(test)]
mod tests {
    use ael_testkit::TestRepo;

    use crate::{ChallengeOptions, Engine, EngineConfig};

    /// Prefix a spec body with the `ael`, `ael.impl`, and `ael.ref` imports every fixture needs.
    fn kcl(body: &str) -> String {
        format!("import ael\nimport ael.impl\nimport ael.ref\n\n{body}")
    }

    #[test]
    fn challenge_flags_sibling_catchall_overlap_and_uses_per_edge_precision() {
        let repo = TestRepo::new();
        repo.with_kcl_mod("mixed_repo", &[]);
        repo.write("src/core/a.ts", "export const a = 1;\n");
        repo.write(
            "src/api/index.ts",
            "import { a } from '../core/a';\nexport const v = a;\n",
        );
        repo.write("native/b.h", "int b(void);\n");
        repo.write(
            "native/a.c",
            "#include \"b.h\"\nint a(void) { return b(); }\n",
        );
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("core") { title = "Core", statement = "Core TS." }
ael.Component("api") { title = "API", statement = "API TS." }
ael.Component("catchall") { title = "Catchall", statement = "Sibling catchall." }
ael.Component("native_a") { title = "Native A", statement = "C caller." }
ael.Component("native_b") { title = "Native B", statement = "C callee." }

impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**")] }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**")] }
impl.Bind(ref.component("catchall")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("native_a")) { code = [impl.glob("native/a.c")] }
impl.Bind(ref.component("native_b")) { code = [impl.glob("native/b.h")] }
"#),
        );

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let report = engine.challenge(&ChallengeOptions::default()).unwrap();
        let rows = report.boundaries.unwrap().items;
        use super::BoundaryFinding::*;
        assert_eq!(
            rows.iter()
                .filter(|row| matches!(row, MultiOwned { .. }))
                .count(),
            2
        );
        assert!(rows.iter().any(|row|matches!(row,MultiOwned{file,components} if file=="src/core/a.ts" && components.iter().any(|c|c=="catchall") && components.iter().any(|c|c=="core"))));
        let precision = |source: &str, target: &str| {
            rows.iter()
                .find_map(|row| match row {
                    Undeclared {
                        from,
                        to,
                        precision,
                        ..
                    } if from == source && to == target => Some(*precision),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(precision("api", "core"), "file-level");
        assert_eq!(
            precision("native_a", "native_b"),
            "file-level (direct-include on C)"
        );
    }
    #[test]
    fn anchors_exclude_ignored_prod_files_and_include_non_indexed_tcl_tests() {
        let mut repo = TestRepo::new();
        repo.with_kcl_mod("c_slice", &[]);
        // Append `[ael] ignore` excluding `src/other.c`.
        let kcl_mod = std::fs::read_to_string(repo.root().join(".ael/kcl.mod")).unwrap();
        std::fs::write(
            repo.root().join(".ael/kcl.mod"),
            format!("{kcl_mod}\n[ael]\nignore = [\"src/other.c\"]\n"),
        )
        .unwrap();
        repo.spec(
            "system.k",
            &kcl(r#"
ael.Component("comp_a") { title = "A", statement = "A component." }
impl.Bind(ref.component("comp_a")) { code = [impl.glob("src/a.c")] }
"#),
        );
        for i in 0..6 {
            repo.write("src/a.c", &format!("int a(void) {{ return {i}; }}\n"));
            repo.write(
                "src/other.c",
                &format!("int other(void) {{ return {i}; }}\n"),
            );
            repo.write("tests/integration/a.tcl", &format!("test a_{i} {{}}\n"));
            repo.commit(&format!("commit {i}"));
        }

        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();
        let anchors = engine.scan_anchors("src/a.c", None, false, 300).unwrap();
        assert!(
            !anchors.contains("src/other.c"),
            "ignored production file must not appear in --anchors: {anchors}"
        );
        assert!(
            anchors.contains("tests/integration/a.tcl"),
            "non-indexed .tcl test must appear in --anchors: {anchors}"
        );
    }
}
