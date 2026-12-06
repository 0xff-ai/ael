//! Native prompts for live AEL workflows.

use ael_engine::{DiffTarget, Engine, EngineResult, GitRev, doc_reference};
use ael_model::Rule;
use rmcp::{
    ErrorData as McpError,
    model::{GetPromptRequestParams, GetPromptResult, Prompt, PromptArgument, PromptMessage, Role},
};

use crate::{params::CheckParams, resources::render_edit_contract};

const PLAN_EDIT: &str = "plan_edit";
const REVIEW_CHANGES: &str = "review_changes";
const AUTHOR_SPEC: &str = "author_spec";

/// Tells a spec author where each field's writing rules live.
const AUTHOR_SPEC_FIELD_HINT: &str = "Before writing an entity, read `ael doc <Kind>` for its kind (MCP: `ael_doc` with `topics: [\"<Kind>\"]`). Each field's comment says how to fill it. `ael doc Documented` covers `title`, `statement` and `description`; `ael doc Symbol File Label Glob` covers each anchor's `purpose`.";

pub(crate) fn list_prompts(architect: bool) -> Vec<Prompt> {
    let mut prompts = vec![
        Prompt::new(
            PLAN_EDIT,
            Some("Plan a file edit using the live system map and the file's edit contract."),
            Some(vec![
                PromptArgument::new("path")
                    .with_description("Repository-relative path to the file being edited.")
                    .with_required(true),
            ]),
        ),
        Prompt::new(
            REVIEW_CHANGES,
            Some("Review worktree changes with the semantic diff and workspace check."),
            Some(vec![
                PromptArgument::new("base")
                    .with_description(
                        "Git revision to compare against the worktree (default HEAD).",
                    )
                    .with_required(false),
            ]),
        ),
    ];
    if architect {
        prompts.push(Prompt::new(
            AUTHOR_SPEC,
            Some("Draft an AEL specification from the live repository scan and authoring guide."),
            None,
        ));
    }
    prompts
}

pub(crate) enum WorkflowPrompt {
    PlanEdit(String),
    /// The base to diff against, and whether the check accepts `.ael/` changes.
    ReviewChanges(GitRev, bool),
    AuthorSpec,
}

impl WorkflowPrompt {
    pub(crate) fn parse(
        request: &GetPromptRequestParams,
        architect: bool,
    ) -> Result<Self, McpError> {
        let arg = |name| {
            request
                .arguments
                .as_ref()
                .and_then(|args| args.get(name))
                .map(|value| {
                    value.as_str().ok_or_else(|| {
                        McpError::invalid_params(
                            format!("prompt argument `{name}` must be a string"),
                            None,
                        )
                    })
                })
                .transpose()
        };
        match request.name.as_str() {
            PLAN_EDIT => {
                let path = arg("path")?.ok_or_else(|| {
                    McpError::invalid_params("prompt `plan_edit` requires `path`", None)
                })?;
                Ok(Self::PlanEdit(path.to_owned()))
            }
            REVIEW_CHANGES => {
                let base = match arg("base")? {
                    Some(raw) => GitRev::parse(raw)
                        .map_err(|err| McpError::invalid_params(err.to_string(), None))?,
                    None => GitRev::head(),
                };
                Ok(Self::ReviewChanges(base, architect))
            }
            AUTHOR_SPEC if architect => Ok(Self::AuthorSpec),
            AUTHOR_SPEC => Err(McpError::invalid_params(
                format!(
                    "{}: prompt `{AUTHOR_SPEC}` needs `ael mcp --architect`",
                    Rule::ModelReadonlySpec
                ),
                None,
            )),
            name => Err(McpError::invalid_params(
                format!("unknown prompt `{name}`"),
                None,
            )),
        }
    }

    pub(crate) fn render(self, engine: &mut Engine) -> EngineResult<GetPromptResult> {
        let text = match self {
            Self::PlanEdit(path) => {
                let contract = render_edit_contract(engine, path, false)?;
                let map = engine.map()?.render_markdown();
                format!(
                    "Plan the requested edit. Identify the owning component, constraints and forbidden dependencies, affected anchors, and verifiers to run. Use the live context below.\n\n{}\n\n{}",
                    map.trim_end(),
                    contract.trim_end()
                )
            }
            Self::ReviewChanges(base, architect) => {
                let diff = engine
                    .diff(&base, &DiffTarget::Worktree)?
                    .render_markdown_with_gate(false);
                // Review comparisons do not change the configured base for verification.
                let opts = CheckParams::default().into_options(architect)?;
                let report = engine.check(&opts)?;
                let status = if report.passed() { "passed" } else { "failed" };
                format!(
                    "Review the worktree changes for architectural regressions. Lead with actionable findings and their file locations. Call out contract text and locked changes that need review, and name any verifiers still to run.\n\n{}\n\n## Workspace check ({status})\n\n{}",
                    diff.trim_end(),
                    report.render_text().trim_end()
                )
            }
            Self::AuthorSpec => {
                let scan = engine.scan()?.render_markdown();
                let guide = doc_reference(&["authoring".into(), "languages".into()], false)?
                    .render_markdown();
                format!(
                    "Draft AEL spec files from the repository scan below. Map components and dependency directions, bind each invariant to concrete verifiers, and flag assumptions that still need confirmation. {AUTHOR_SPEC_FIELD_HINT} Check the draft with ael_check before it is locked.\n\n{}\n\n{}",
                    scan.trim_end(),
                    guide.trim_end()
                )
            }
        };
        Ok(GetPromptResult::new(vec![PromptMessage::new_text(
            Role::User,
            text,
        )]))
    }
}

#[cfg(test)]
mod tests {
    use ael_engine::{Engine, EngineConfig};
    use ael_testkit::TestRepo;

    use super::{AUTHOR_SPEC_FIELD_HINT, WorkflowPrompt};

    fn author_spec_prompt_text() -> String {
        let mut repo = TestRepo::new();
        repo.with_kcl_mod("repo", &[])
            .spec(
                "system.k",
                "import ael\n\nael.Component(\"core\") { title = \"Core\", statement = \"Runs the service.\" }\n",
            )
            .write("src/lib.rs", "pub fn run() {}\n");
        repo.commit("initial");
        let mut engine = Engine::new(EngineConfig::new(repo.root())).unwrap();

        let prompt = WorkflowPrompt::AuthorSpec.render(&mut engine).unwrap();
        let json = serde_json::to_value(&prompt).unwrap();
        json["messages"][0]["content"]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn author_spec_prompt_points_to_kind_docs() {
        let text = author_spec_prompt_text();

        assert!(text.contains(AUTHOR_SPEC_FIELD_HINT), "{text}");
        assert!(text.contains("ael doc <Kind>"), "{text}");
        assert!(text.contains("ael doc Documented"), "{text}");
    }

    #[test]
    fn author_spec_prompt_embeds_the_languages_topic() {
        let text = author_spec_prompt_text();

        assert!(text.contains("\n# Languages\n"), "{text}");
        assert!(
            text.contains("- Label comments: `# @ael-label <tag>`"),
            "{text}"
        );
    }
}
