# Contributing to AEL

Thank you for contributing to AEL. Before opening a large pull request—especially one that changes `.ael/`, `schema/`, or language-engine semantics—please open an issue first so we can align on scope.

## Repository layout

- `crates/` — Rust workspace with core crates, language packs, the CLI and daemon, the WASI compiler, and the test helper `ael-testkit`.
- `ui/` — Workbench web UI (TypeScript, Vite, Vitest, Playwright).
- `schema/` — Built-in KCL schemas and packs.
- `skills/` — Coding agent skills (installed by `ael setup`).
- `.ael/` — AEL's own architectural specification and pin file.

## Development setup

One-time setup: run `mise install` (pins Node, Bun, `cargo-nextest`, `cargo-mutants`, `shellcheck`, and `actionlint`; Rust is pinned by `rust-toolchain.toml`). Run `mise tasks` to list all tasks.

```sh
# Fast Rust inner loop
mise run test -- -p <crate> -E 'test(<substring>)'

# UI unit and live-engine contract tests (builds `ael` first)
mise run ui-test

# Run all checks (pass -- --no-e2e while iterating)
mise run ci
```

See [AGENTS.md](AGENTS.md) for how to orient with `ael` and the repository's testing rules.

## The `.ael/` trust model

AEL dogfoods its own spec under `.ael/`:

- **`.ael/` is read-only by default.** Editing `.ael/` or a bound verifier test causes `ael check` to fail until explicitly accepted and re-pinned (`ael pin`).
- **Do not edit pinned verifiers** (listed in `.ael/ael.pins`) unless the spec change is intentional and explained in your PR; add a new test instead.
- **`CODEOWNERS` protects `/.ael/`, `/.github/`, and `/scripts/`.** PRs touching these paths require maintainer review.

## Filing observations and campaigns

Continuous improvement campaigns (such as [`specgen`](https://github.com/0xff-ai/ael/issues/39) for agent-assisted spec generation) use pinned root issues whose catalogs update automatically. Check the campaign's root issue before opening a new observation so we can group evidence cleanly.
