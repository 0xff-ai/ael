import ael
import ael.ref

ael.Requirement("deterministic_verification") {
    title = "Deterministic verification"
    statement = "Developers and CI can reproduce findings from the same specification, repository inputs and options without model calls."
}

ael.Requirement("author_workspace") {
    title = "Author a repository specification"
    statement = "Teams can start from an existing codebase, discover boundaries and extend the built-in vocabulary with local rules."
}

ael.Requirement("edit_guidance") {
    title = "Guidance before editing"
    statement = "An agent can identify ownership, prohibited dependencies, governing decisions and relevant tests before changing or creating a file."
}

ael.Requirement("review_changes") {
    title = "Review behavioral changes"
    statement = "Reviewers can distinguish broken promises from intentional changes to contracts and their pinned evidence."
}

ael.Requirement("interactive_queries") {
    title = "Reuse repository analysis"
    statement = "Editors and hooks can query the same worktree repeatedly without recompiling unchanged inputs on every request."
}

ael.Requirement("explore_workspace") {
    title = "Explore a workspace"
    statement = "Readers can navigate from architecture to behavior and evidence in a live Workbench or a static deployment."
}

ael.Requirement("agent_feedback") {
    title = "Feedback during edits"
    statement = "Agents receive repository guidance and feedback on new violations, and maintainers can gate commits on staged changes."
}

ael.Constraint("static_evidence") {
    title = "Limits of static evidence"
    category = "policy"
    statement = "Verification uses declared relationships and observable source evidence without executing bound tests or treating prose as proof."
    description = "A body-only edit can escape signature drift. Dynamic dependencies can escape import checks. Review the statements and run verifiers separately."
    scope = [ref.component("core"), ref.component("ael_wasm")]
}

ael.Constraint("portable_compilation") {
    title = "Browser compilation boundary"
    category = "platform"
    statement = "The browser compiler must build for WASI without native source grammars or repository access through gix."
    scope = [ref.component("ael_wasm"), ref.component("ael_kcl"), ref.component("ael_model")]
}

ael.Constraint("review_authority") {
    title = "Human review authority"
    category = "policy"
    statement = "Maintainers review changes to specifications and pins against a trusted base independently of local acceptance."
    scope = [ref.component("ael_cli"), ref.component("ael_engine"), ref.component("delivery")]
}

ael.Assumption("trusted_base") {
    title = "Trusted review base"
    statement = "CI selects the intended target branch baseline and repository policy requires review of changes to protected files."
    if_broken = "An author could replace a verifier and its pin together and present a clean check against the replacement."
}
