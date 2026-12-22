# AEL self-specification (`.ael/`)

This specification models AEL's 20-crate Rust workspace, built-in KCL schemas, Workbench web UI, and distribution packages, and is verified continuously by `ael check` and `ael diff --fail-on-breaking`. Use `ael challenge` for advisory review.

- **102 entities** across intent (`19`), architecture (`46`), behavior (`25`), and reasoning (`12`).
- **38 components** owning all `337` indexed production files (`0` unowned, `0` multi-owned, `0` boundary divergences, `0` absences).
- **48 pinned signatures**, **52 pinned verifiers**, and **29 declared `impl.Gap` entries**.

## Known unmodeled obligations (audit backlog)

Comparing this specification against AEL's source invariants leaves four obligations that exist in code and tests today and remain candidates for promotion in future `ael-edit` revisions (also see [#101](https://github.com/0xff-ai/ael/issues/101) for first-class `impl.Unmodeled` territory support):

1. **Specification containment against symlinks and junctions (`component.ael_kcl`, `component.ael_engine`):** Rejection of symlinks and Windows junctions inside `.ael/` inputs and `.ael/.gen` materialization (`crates/ael-kcl/src/layout.rs`, `crates/ael-kcl/src/compiler.rs`, `crates/ael-engine/src/spec_fs.rs`) is enforced by code and tests without a dedicated `Invariant` entity.
2. **Hook session-state containment (`component.ael_cli`):** Worktree-escape rejection on agent hook session-state paths (`crates/ael-cli/src/hook.rs`, `crates/ael-cli/src/hook/install.rs`) is not modeled separately from `operation.ael_cli::enforce_agent_and_git_hooks`.
3. **Non-waivable trust-rule partition (`component.ael_model`):** The partition between waivable structural rules and non-waivable trust rules (`spec/*`, `pin/*`, `change/*`, `drift/verifier-modified`, `drift/label-modified`, `bind/unbound-file`, `arch/deprecated-caller` in `crates/ael-model/src/rule.rs`) is enforced by `Rule::is_waivable` without a dedicated `Constraint` entity.
4. **CLI exit-code table parity (`component.ael_cli`):** `crates/ael-cli/src/main.rs` tests that `--help` renders the exit-code table descriptions, while mechanical parity between the help table and `ErrorCode::exit_code()` remains unverified and unmodeled.
