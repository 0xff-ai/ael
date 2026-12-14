# AEL self-specification (`.ael/`)

This specification was generated from scratch by a coding agent running the v0.3 `ael-init` skill against a clean checkout with prior `.ael/` history removed, and committed without manual edits to the generated `.k` files or `.ael/ael.pins`.

- **87 entities** across intent (`18`), architecture (`33`), behavior (`25`), and reasoning (`11`).
- **25 components** owning all `302` indexed production files (`0` unowned, `0` multi-owned, `0` boundary divergences).
- **47 pinned signatures**, **51 pinned verifiers**, and **28 declared `impl.Gap` entries**.

## Known unmodeled obligations (post-init audit backlog)

Comparing this clean-room specification against AEL's source invariants identified five obligations that exist in code and tests today and remain candidates for promotion in future `ael-edit` revisions (also see [#101](https://github.com/0xff-ai/ael/issues/101) for first-class `impl.Unmodeled` territory support):

1. **CLI dependency prohibitions (`component.ael_cli`):** `crates/ael-cli/Cargo.toml` omits direct dependencies on `ael-ast`, `ael-kcl`, `gix`, `tree-sitter`, `kcl-runner`, and `ui/`, while `.ael/system.k` does not yet declare explicit `Component.forbids` edges from `ael_cli` to `ael_ast`, `ael_kcl`, or `workbench`.
2. **Specification containment against symlinks and junctions (`component.ael_kcl`, `component.ael_engine`):** Rejection of symlinks and Windows junctions inside `.ael/` inputs and `.ael/.gen` materialization (`crates/ael-kcl/src/layout.rs`, `crates/ael-kcl/src/compiler.rs`, `crates/ael-engine/src/spec_fs.rs`) is enforced by code and tests without a dedicated `Invariant` entity.
3. **Hook session-state containment (`component.ael_cli`):** Worktree-escape rejection on agent hook session-state paths (`crates/ael-cli/src/hook.rs`, `crates/ael-cli/src/hook/install.rs`) is not modeled separately from `operation.ael_cli::enforce_agent_and_git_hooks`.
4. **Non-waivable trust-rule partition (`component.ael_model`):** The partition between waivable structural rules and non-waivable trust rules (`spec/*`, `pin/*`, `change/*`, `drift/verifier-modified`, `drift/label-modified`, `bind/unowned-file`, `arch/deprecated-caller` in `crates/ael-model/src/rule.rs`) is enforced by `Rule::is_waivable` without a dedicated `Constraint` entity.
5. **CLI exit-code table parity (`component.ael_cli`):** `crates/ael-cli/src/main.rs` tests that `--help` renders the exit-code table descriptions, while mechanical parity between the help table and `ErrorCode::exit_code()` remains unverified and unmodeled.
