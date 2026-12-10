# Agent development and testing guide

AEL is a Unix-only Rust workspace: six production crates and the dev-only `ael-testkit`. The Workbench UI is in `ui/`.

## Commands

- **Inner loop (Rust):** `cargo nextest run -p <crate> -E 'test(<substring>)'`
- **Merge gate:** `./scripts/gate.sh`, which CI also runs. Pass `--no-e2e` to skip Playwright while iterating.
- **UI unit and live-contract suite:** `cargo build --bin ael && pnpm --dir ui test`

## Testing rules

1. **Write a new test as a focused `#[test]` for one behavior.** Leave existing table-driven tests as they are. Add a row to a table only for a pure data case, and only in a test that is not locked.
2. **Do not edit a locked verifier.** `.ael/ael.lock` records the tests and files that this repository's spec binds as verifiers, `crates/ael-engine/tests/it/assertions.rs` among them. Editing one fails `ael check` with `drift/verifier-modified` until `ael lock` records the new version. The new lock is a change under `.ael/`, which an architect has to accept. Add a new `#[test]` instead.
3. **Pass `AEL_NO_DAEMON=1` in tests and scripts**, so that a short-lived temp repository never starts a background daemon. The exception is a test of the `ael serve` lifecycle.
4. **Keep Rust tests hermetic.** Never compile the checked-in `.ael/` or `crates/ael-testkit/fixtures/specs/*/.ael/` in place from a Rust test. Copy it to a `TempDir` first. The UI Vitest and Playwright suites are different: they compile the real repository and those fixtures through `ael serve --workspace` on purpose.
5. **Keep the Rust and UI JSON contract in sync.** After a change to a serialized report struct or to `ael_model::Rule`, run `cargo build --bin ael`, then `pnpm --dir ui gen:schema`, then `pnpm --dir ui test`. `ui/scripts/engine.ts` refuses a binary older than the Rust sources, and `ui/src/ael/schema.test.ts` compares `Rule` with `ael doc rules --json`.
