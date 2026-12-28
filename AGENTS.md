# AEL

AEL (Agentic Engineering Language) is an open, machine-checked representation of a repository's intent, architecture, behavior, and reasoning. It lives alongside the code in `.ael/`, binds directly to source files, symbols, and tests, and verifies deterministically with zero LLM calls—keeping fast-moving codebases understandable to the people responsible for them while coding agents change them.

This repository dogfoods AEL. Use `ael` itself rather than relying on prose for architecture, boundaries, and design decisions.

## How to work here

1. **Orient:** Run `ael map` to see the repository's components, forbidden dependencies, constraints, and invariants.
2. **Before editing a file:** Run `ael contract <file>` to see its owner, forbidden imports, governing decisions, and bound tests. Use `ael inspect <id>` or `ael history <id>` when you need more detail.
3. **After editing:** Run `ael check`.
4. **Do not edit `.ael/` or bound tests to silence a failure.** Committed specs and bound verifiers are read-only during routine edits (`ael check` exits `3`). Never pass `--allow-spec-edit` yourself; if a task requires a spec or verifier change, stop and ask.

## Repository layout

- `crates/` — Rust workspace (core crates, CLI/daemon, WASI compiler, and dev-only `ael-testkit`).
- `ui/` — Workbench web UI (TypeScript, Vite, Vitest, Playwright).
- `schema/` — Built-in KCL schemas and packs.
- `skills/` — Coding agent skill installed by `ael setup`.
- `.ael/` — This repository's own specification and pin file.

## Commands

Tooling is pinned by `mise.toml` and `rust-toolchain.toml` (`mise install` once; `mise tasks` lists everything):

- **Rust tests:** `mise run test -- -p <crate> -E 'test(<substring>)'`
- **UI tests:** `mise run ui-test` (builds `ael` first)
- **CI checks:** `mise run ci` (pass `-- --no-e2e` while iterating, or `-- --spec-only` for spec and pin checks)

## Testing rules

- **Test public APIs and end-to-end flows**, not private helpers; assert typed data, structural invariants, and exit codes rather than brittle strings.
- **Keep multi-line fixtures on disk:** put test input files longer than a few lines under `crates/<crate>/tests/fixtures/<suite>/<test>/` and load them with `TestRepo::copy_dir(fixture_path!(..))` or `fixture_str!(..)`. Expected output, runtime-generated text and byte-level edge cases (CRLF, non-UTF-8) stay inline.
- **Keep Rust tests hermetic:** never compile checked-in `.ael/` fixtures in place—copy them to a `TempDir` first.
- **Set `AEL_NO_DAEMON=1`** in tests and scripts that invoke `ael` against temporary repositories (except daemon lifecycle tests).

## Campaigns

Continuous improvement campaigns (such as `specgen`) live in `.github/campaigns.json`, each with a pinned root issue whose catalog updates automatically. Check the campaign's root issue (`gh issue view <N>`) before filing a new observation, open one labeled issue per concrete observation (without editing the auto-generated catalog block), and link `Fixes #<N>` in the resolving PR. See [CONTRIBUTING.md](CONTRIBUTING.md) for details.
