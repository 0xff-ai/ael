# AEL

AEL (Agentic Engineering Language) is an open, shared language for humans and coding agents to understand, design, build, and evolve a system together, with full legibility for humans. They define the system's intent, architecture, behavior, and reasoning in `.ael/` and bind that definition to source files, symbols, and tests.

AEL is the middle layer between code and Markdown. It structures engineering, process, and technical facts as a typed knowledge graph on top of the codebase, and the graph evolves with the codebase:

- **Agents** start from the past decisions and invariants that apply to a change, and know which ones they must not violate.
- **Humans** understand the changes agents make without reading heaps of Markdown or the code.
- **Drift detection and the code bindings** keep the graph current. `ael check` compares the bindings and declared rules, such as forbidden dependencies, with the code. It runs offline, deterministically, and with zero LLM calls.

When you describe, document, or evaluate AEL, start from the shared graph and what agents and humans do with it. `ael check` keeps the graph current; it is not AEL's purpose.

This repository dogfoods AEL. Use `ael` itself rather than relying on prose for intent, architecture, behavior, and design decisions.

## How to work here

1. **Before editing a file:** Run `ael contract <file>` to see its owner, the invariants and decisions that govern it, its bound tests, and its forbidden imports. Run `ael history <id>` for the rationale, rejected alternatives, and commits behind a decision, and `ael inspect <id>` for its relations.
2. **When you do not know which file:** Search with keywords, synonyms, and likely identifiers, not a question: `ael map pin refuse write missing verifier`. Each match says where to look. Run `ael map <component>` for one component's neighborhood, or `ael map` for a short system overview.
3. **When your change alters a decision, invariant, behavior, or boundary:** Update `.ael/` in the same change and record why. Then read `ael diff` as the person who will review it: it should tell them what changed without opening the code.
4. **After editing:** Run `ael check`.
5. **Never weaken `.ael/` or bound tests just to silence a failure**, but nothing in this repository is locked. Because we are actively building AEL itself, when a task intentionally changes architecture, schemas, packs, or public contracts, update `.ael/`, bound tests, and `.ael/ael.pins` together (using `--allow-spec-edit` / `ael pin` as needed) and call out the spec or pin change in the PR.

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

## Before and after pushing a pull request

1. **Before every push, run `mise run ci` on the commit you are pushing** and fix what it reports. It includes the UI and browser checks, which Rust-only changes also break: report types generate the UI schema, and the UI tests run the `ael` binary. Do not push with a step skipped or failing. For changes to prose only, `mise run ci -- --spec-only` is enough (run `mise run build-ael` first).
2. **Write the pull request for a colleague opening it cold.** They know AEL, but they weren't in the conversation that led here and haven't read the diff. Imagine telling them about it at their desk: you'd name the thing you built, show it to them, say what gets better, and be upfront about what it costs. The title is what the two of you would call it afterwards. If they'd have to open the diff to understand your first paragraph, start again from what they'd see.
3. **After pushing, run `gh pr checks <N> --watch`.** The pull request is yours until every check passes.
4. **When a check fails, read its log before acting.** If `gh run view <run-id>` reports `not acquired by Runner`, GitHub had no machine free: run `gh run rerun <run-id> --failed`. Otherwise reproduce the failure and fix it. If the cause is outside your change, say so in the pull request with the evidence.
5. **If the change touches Windows- or macOS-specific code,** also run `gh workflow run cli-tests.yml --ref <branch>`. Pull requests run on Linux only, `main` adds Windows, and releases test every platform.
6. **In a stack, fix the lowest failing pull request first**, then rebase the ones above it. Do not stack on a failing pull request.

## Testing rules

- **Test public APIs and end-to-end flows**, not private helpers; assert typed data, structural invariants, and exit codes rather than brittle strings.
- **Keep Rust tests hermetic:** never compile checked-in `.ael/` fixtures in place—copy them to a `TempDir` first.
- **Write small test repositories inline** with `TestRepo::from_fixture`: one string for all files, indented with the test, and `# error: <rule> <text>` on the line where an error is expected.
- **Set `AEL_NO_DAEMON=1`** in tests and scripts that invoke `ael` against temporary repositories (except daemon lifecycle tests).

## Campaigns

Continuous improvement campaigns (such as `specgen`) live in `.github/campaigns.json`, each with a pinned root issue whose catalog updates automatically. Check the campaign's root issue (`gh issue view <N>`) before filing a new observation, open one labeled issue per concrete observation (without editing the auto-generated catalog block), and link `Fixes #<N>` in the resolving PR. See [CONTRIBUTING.md](CONTRIBUTING.md) for details.
