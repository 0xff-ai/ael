# Agent development and testing guide

AEL is a Unix-only Rust workspace: six production crates and the dev-only `ael-testkit`. The Workbench UI is in `ui/`.

## Commands

One-time setup: `mise install`. It pins Node, Bun, cargo-nextest, cargo-mutants, shellcheck and actionlint; Rust is pinned by `rust-toolchain.toml`. `mise tasks` lists every task.

- **Inner loop (Rust):** `mise run test -- -p <crate> -E 'test(<substring>)'`
- **Format and lint:** `mise run fmt`, then `mise run lint` (fmt check, clippy `-D warnings`, scripts typecheck/test, actionlint).
- **Merge gate:** `mise run gate`, which CI also runs. Pass `-- --no-e2e` to skip Playwright while iterating, or `-- --spec-only` for spec/lock checks only.
- **Gate the working tree:** `mise run gate-worktree -- [--base REV] [--no-e2e | --spec-only]` runs the gate on uncommitted work as a throwaway commit in a temporary worktree, with a per-checkout `target/gate-worktree/`.
- **UI unit and live-contract suite:** `mise run ui-test`, which builds `ael` first.
- **Scoped mutation audits:** `mise run mutants -- -p <crate> -f <file>` (or `--in-diff <patch>`) for Rust; `mise run mutants-ui` for `ui/`.

## Testing rules

1. **Test public APIs and real end-to-end flows only.** Do not test private helper internals or restate constants/derives. Reserve in-module `#[cfg(test)]` strictly for pure algorithms whose invariants cannot be isolated through a crate's public boundary.
2. **Avoid brittle concrete string or snapshot matching.** Assert typed deserialized DTOs, structural invariants, exit codes, and ARIA roles / URL state / zero console errors in Playwright. *(Exception: agent-facing `ael doc` semantic fact tables, consolidated into a single table test rather than scattered prose-asserting functions.)*
3. **Parameterize finite matrices and fuzz invariants with Hegel.**
   - Use focused `#[test]` functions (or `it()` / `test()` in Vitest) for `verified_by` verifier anchors, because `ael-ast` currently indexes `#[test]` / `it()` / `test()` only.
   - For non-verifier tests, use `#[rstest]` with named `#[case::name(...)]` in Rust (and `it.each` in Vitest) for finite matrices — split only repetitive or slow loops so cheap pure loops do not explode into hundreds of `nextest` processes.
   - Use **Hegel** (`hegeltest` in Rust, `@hegeldev/hegel` in TypeScript/Vitest) for property-based testing with automatic shrinking. Always disable or redirect `.hegel/` database writes (`database = hegel::Database::Disabled` / `Settings::database(None)` or under `target/`) and use a fixed seed + bounded case count during mutation runs (`HEGEL_SEED`, `HEGEL_TEST_CASES`).
4. **Verify test strength with mutation testing.** Run `mise run mutants` (`cargo-mutants`, configured in `.cargo/mutants.toml`) for Rust and `mise run mutants-ui` (StrykerJS) for `ui/` as scoped quality audits. Treat surviving mutants as signals for real logic gaps — never delete tests mechanically from mutant output.
5. **Do not edit a locked verifier or its helpers.** `.ael/ael.lock` records the tests (`verifier_symbols`, e.g. in `crates/ael-engine/tests/it/drift_change_diff.rs`) and whole files (`verifier_files`, e.g. `crates/ael-cli/tests/cli_e2e.rs`) that this repository's spec binds as verifiers. Editing a locked verifier fails `ael check` with `drift/verifier-modified` until `ael lock` records the new version (a `.ael/` change an architect must accept). Keep shared helpers called by locked tests (such as `crates/ael-engine/tests/it/assertions.rs`) intact as well; add a new test instead.
6. **Pass `AEL_NO_DAEMON=1` in tests and scripts**, so that a short-lived temp repository never starts a background daemon. The exception is a test of the `ael serve` lifecycle.
7. **Keep Rust tests hermetic.** Never compile the checked-in `.ael/` or `crates/ael-testkit/fixtures/specs/*/.ael/` in place from a Rust test. Copy it to a `TempDir` first. The UI Vitest and Playwright suites are different: they compile the real repository and those fixtures through `ael serve --workspace` on purpose.
8. **Keep the Rust and UI JSON contract in sync.** After a change to a serialized report struct or to `ael_model::Rule`, run `mise run build-ael`, then `mise run schema`, then `mise run ui-test`. `ui/scripts/engine.ts` refuses a binary older than the Rust sources, and `ui/src/ael/schema.test.ts` compares `Rule` with `ael doc rules --json`.

## Campaigns and observations

Continuous improvement campaigns (such as `specgen`) are registered in `.github/campaigns.json`, each with a pinned root issue whose catalog is maintained automatically.

- **Before filing:** Read the campaign's root issue (`gh issue view <N>`) to check open and recently closed observations. Comment on an existing issue with new evidence rather than opening a duplicate.
- **Filing:** Open one issue per concrete observation with the campaign label (e.g., `specgen`) and include target repo/commit, symptom, exact snippet or command output, expected behavior, and candidate lever (`skill`, `ael doc`, `cli/engine`, `ast`, or `ui`). Never edit the auto-generated catalog block in the root issue.
- **Resolving:** Link `Fixes #<N>` in the PR and note which lever changed and how it was verified.
