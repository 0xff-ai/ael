<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/og-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/og-light.png">
    <img alt="The AEL wordmark above the words Agentic Engineering Language, with bars in four colours labelled Intent, Architecture, Behavior, and Reasoning" src="assets/og-light.png" width="100%">
  </picture>
</p>

<h1 align="center">Agentic Engineering Language (AEL)</h1>

<p align="center">
  AEL is an open, shared language for humans and coding agents to model and evolve a system together, with full legibility for humans. It structures the system's intent, architecture, behavior, and reasoning as a knowledge graph bound to the code.
</p>

<p align="center">
  <a href="#live-examples">Live examples</a> |
  <a href="#quick-start">Quick start</a> |
  <a href="#a-real-change-in-ael">A real change</a> |
  <a href="#example">Example</a> |
  <a href="#how-it-works">How it works</a> |
  <a href="#trust-model">Trust model</a> |
  <a href="DESIGN_PRINCIPLES.md">Design principles</a> |
  <a href="https://ael.sh/docs">Docs</a> |
  <a href="https://ael.sh/w/sqlite">Workbench</a> |
  <a href="https://github.com/0xff-ai/ael/discussions">Discussions</a>
</p>

> **Help shape AEL.** We're building a common language for agentic engineering, and there's a lot left to discover. We're moving fast, experimenting with new ideas, and learning from every codebase people try AEL on.
>
> [Tell us what you're doing with AEL](https://github.com/0xff-ai/ael/discussions/84). If you hit a bug or a rough edge, ask your coding agent to [file an issue](https://github.com/0xff-ai/ael/issues/new/choose) with a small example.
>
> [Changelog](https://ael.sh/changelog) | [Roadmap](https://github.com/0xff-ai/ael/discussions/87) | [How AEL evolves](EVOLUTION.md)

<a id="live-examples"></a>

---

<p align="center"><b>Live examples</b></p>

<div align="center">
<table>
  <tr>
    <td align="center" width="25%">
      <h3><a href="https://ael.sh/w/sqlite">SQLite ↗</a></h3>
      <a href="https://github.com/0xff-ai/ael-examples/tree/main/sqlite/.ael">spec</a><br><br>
    </td>
    <td align="center" width="25%">
      <h3><a href="https://ael.sh/w/redis">Redis ↗</a></h3>
      <a href="https://github.com/0xff-ai/ael-examples/tree/main/redis/.ael">spec</a><br><br>
    </td>
    <td align="center" width="25%">
      <h3><a href="https://ael.sh/w/tokio">Tokio ↗</a></h3>
      <a href="https://github.com/0xff-ai/ael-examples/tree/main/tokio/.ael">spec</a><br><br>
    </td>
    <td align="center" width="25%">
      <h3><a href="https://ael.sh/w/preact">Preact ↗</a></h3>
      <a href="https://github.com/0xff-ai/ael-examples/tree/main/preact/.ael">spec</a><br><br>
    </td>
  </tr>
</table>
</div>

---

AEL is the middle layer between code and Markdown. It structures engineering, process, and technical facts as typed [KCL](https://kcl-lang.io) entities in `.ael/`, versioned alongside the code. References between entities, and bindings to files, AST symbols, and tests, form a knowledge graph on top of the codebase that evolves with the codebase.

- **Agents start from past decisions and invariants.** `ael contract <file>` shows your agent the decisions, invariants, and boundaries that apply to a file before it edits it. `ael history <id>` shows the reasons and the rejected alternatives.
- **Humans understand what agents change** without reading heaps of Markdown or the code. `ael diff` lists the decisions, invariants, behavior, and boundaries that a change adds, amends, or removes. The Workbench (`ael serve`) shows the system map, forbidden dependencies, health checks, and spec side by side, with the history of each entity.
- **Drift detection and the code bindings keep the graph current.** `ael check` compares the spec with the code's syntax trees, with zero LLM calls. It reports broken boundaries, changed signatures, missing anchors, and changes to bound tests.
- **Your agent drafts the spec.** `ael setup` installs guidance for drafting, revising, and working within a specification.

<p>
  <a href="https://ael.sh/w/self">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/workbench-dark.png">
      <source media="(prefers-color-scheme: light)" srcset="assets/workbench-light.png">
      <img alt="AEL Workbench showing AEL's own system map, forbidden boundaries, and .ael/system.k" src="assets/workbench-light.png" width="100%">
    </picture>
  </a>
</p>

## Quick start

<a id="install"></a>

1. **Install AEL** on macOS or Linux, or run it in Docker.

   | Shell installer | [Homebrew](https://github.com/0xff-ai/homebrew-tap) | Docker |
   | --- | --- | --- |
   | `curl -fsSL https://ael.sh \| sh` | `brew install 0xff-ai/tap/ael` | `docker run --rm ghcr.io/0xff-ai/ael --version` |

   Then run this inside any Git repository:

   ```sh
   ael setup
   ```

   `ael setup` scans your repository, initializes `.ael/kcl.mod`, installs the agent skills, summarizes what it found, and prints a ready-to-paste prompt for your coding agent. To run `ael check` automatically, install hooks separately with `ael hook install claude-code` or `ael hook install git-pre-commit`. For Pi, run `ael hook install pi` in the project or `ael hook install pi --global` for all sessions. Pi is opt-in and excluded from `ael hook install all`.

2. **Hand the prompt to your coding agent.** Your agent drafts `.ael/` from the codebase, reconciles it against live imports and Git history (`ael vet`), and checks it (`ael check`).

3. **Open the Workbench** to inspect the system map, forbidden boundaries, and `.ael/` specs side by side, review what was drafted, and commit `.ael/`:

   ```sh
   ael serve
   ```

   To share it without a server, `ael export <DIR>` writes the Workbench as a static site for any file host. The text of project files stays out unless you pass `--source`, but the site does show paths, commit subjects and authors, and the signatures of bound symbols, including the values of bound constants. `--data-only` writes just the data file.

> Hooks invoke `ael` from `PATH`. On **Windows**, download `ael-x86_64-pc-windows-msvc.zip` from [GitHub Releases](https://github.com/0xff-ai/ael/releases).

### Agent skills

Start with `ael setup`. If your CLI predates the `ael skill` command, setup installs the bundled skill automatically. Run `ael doc` for your installed version.

On builds with skill management, run `ael skill list` anywhere. Use `ael skill show understand` to explore a repository, `ael skill show init` for the first meaningful specification, `ael skill show edit` to revise or review one, and `ael skill show code` to implement changes under existing contracts. Each command prints the complete workflow shipped with your CLI.

`ael skill install` refreshes all four skills under `.agents/skills/` and also under `.claude/skills/` when the project has `CLAUDE.md` or `.claude/`. Use `--all` for both. Interactive `ael setup` prompts for skill targets; pass `--skills auto|all|none` to skip the prompt (`--non-interactive` defaults to `auto`). Hooks are managed separately.

Review changes with `ael skill install --dry-run` or `ael skill uninstall --dry-run`. Installation retires an unchanged legacy `ael` skill only after all four replacements are in place. Uninstall removes only unchanged AEL-managed project copies. Edited and externally managed files stay in place. Run `ael doctor` to find conflicts or a legacy global Claude skill that needs manual review.

<details>
<summary>More install options (Docker notes, nightly builds, build from source, manual setup)</summary>

**Docker** (Linux amd64 and arm64): `ghcr.io/0xff-ai/ael` tracks the latest stable release; pre-releases use `ghcr.io/0xff-ai/ael:next`. Mount only trusted repositories. The image disables the daemon and accepts Git repositories owned by any user.

**Nightly builds:** the [`nightly` prerelease](https://github.com/0xff-ai/ael/releases/tag/nightly) has binaries built from `main` for every supported platform. The macOS binaries are not notarized. To install one in `~/.local/bin`, replace the target with yours:

```sh
mkdir -p ~/.local/bin
curl -fsSL https://github.com/0xff-ai/ael/releases/download/nightly/ael-x86_64-unknown-linux-gnu.tar.gz | tar -xz -C ~/.local/bin
```

**From source** with the embedded Workbench (requires [Bun](https://bun.sh)):

```sh
git clone https://github.com/0xff-ai/ael.git && cd ael
bun install --cwd ui --frozen-lockfile && bun run --cwd ui build
cargo install --path crates/ael-cli --features embed-ui
```

For a CLI-only install, skip the Bun step and omit `--features embed-ui`.
During development, `mise run build` builds the current Workbench and embeds it in
`target/debug/ael`. Plain `cargo build` leaves the Workbench out even if `ui/dist` exists.
You can still serve a separate build with `ael serve --ui-dir ui/dist`.

**Manual setup:** run `ael doc onboarding` for the manual workflow and `ael doc authoring` for risk tiers and entity sizing.

</details>

## A real change in AEL

[One commit in this repository](https://github.com/0xff-ai/ael/commit/a8fe23585df02cf8840a90801ab2806fe2a64904) moved every file that AEL keeps outside repositories into one directory. It changed 24 files. The output below is from this repository, and `…` marks lines left out.

**A human reads what was decided.** `ael diff` compares the spec before and after the commit. The design change is one entry:

```console
$ ael diff --base 'a8fe2358^' a8fe2358
…
## Semantic changes

- **ADDED** `decision.one_state_directory` — Compiled specs, hook sessions and daemon endpoints live below one per-user state directory, and each of the three deletes its own entries once they are unused for long enough.
…
```

`ael history` gives the reason, the rejected alternatives, and the commit:

```console
$ ael history decision.one_state_directory
# History: `decision.one_state_directory`

- **Kind:** Decision
- **Defined at:** `.ael/reasoning.k:107`
- **Statement:** Compiled specs, hook sessions and daemon endpoints live below one per-user state directory, and each of the three deletes its own entries once they are unused for long enough.
- **Rationale:** A user can find, inspect and delete everything AEL keeps outside repositories in one place. Nothing in it is authored, so deleting it loses no work.
- **Rejected alternatives:**
  - `directory_per_purpose`: Following the XDG cache, state and runtime directories separately spread the files over three roots, with different fallbacks on each platform.
  - `home_dot_ael`: A directory named .ael marks a workspace, so the home directory would look like one.

## Git provenance

- `a8fe2358` (2026-12-30T17:47:45+00:00, Raúl Kripalani) **introduced** [one_state_directory]: refactor(cli,engine,kcl)!: keep everything outside repositories in one state directory (#318)

_Pass `--full` to include commit bodies (1 commit has body text)._
```

**The next agent starts from that decision.** Suppose you ask an agent to make `ael doctor` remember its last result. A separate cache directory would be a reasonable first idea. The contract of the file, which the agent reads before editing, lists the decision:

```console
$ ael contract crates/ael-cli/src/doctor.rs
…
**Decisions**
…
- `decision.one_state_directory` — Keep user files in one directory — Compiled specs, hook sessions and daemon endpoints live below one per-user state directory, and each of the three deletes its own entries once they are unused for long enough.
…
```

Its history says that a directory for each purpose was considered, and why it was rejected. No forbidden import is involved, and `ael check` passes if the agent adds that cache directory anyway. The agent can avoid the mistake because it read the decision first.

**Drift detection keeps the spec current.** The commit also changed two tests that the spec binds to operations. With the same code and the spec from before the commit, `ael check` fails:

```console
$ ael check
ael check: 102 entities | 0 active changes | 2 errors, 0 warnings
…
[ERROR] drift/verifier-modified  crates/ael-cli/tests/compile_cache.rs:243: verifier `packages_in_the_kcl_vendor_directory_are_ignored` for operation.load_workspace modified in `crates/ael-cli/tests/compile_cache.rs` since `.ael/ael.pins`
…
[ERROR] drift/verifier-modified  crates/ael-cli/tests/cli_e2e.rs:4269: verifier `per_worktree_daemon_auto_starts_serves_cli_and_stops_cleanly` for operation.serve_uds_daemon modified in `crates/ael-cli/tests/cli_e2e.rs` since `.ael/ael.pins`
…
```

The errors stay until the changed tests are reviewed and `ael pin` records them. `ael check` does not notice that the new decision is missing from the spec. The author records it, and the reviewer looks for it in `ael diff`.

## Example

`ael check` also compares declared dependency boundaries with the imports in the code.

A minimal slice from [Redis's spec](https://ael.sh/w/redis) in `.ael/system.k` keeps the `ae` event loop strictly below the networking layer and records why:

```kcl
import ael
import ael.impl
import ael.ref

ael.Component("event_loop") {
    title = "AE event loop"
    statement = "Portable epoll/kqueue/select reactor driving all file and timer events."
    forbids = [
        ref.Component("networking", per = ref.Decision("threaded_io_not_execution"))
    ]
    binds = [impl.Bind {code = [impl.Glob("src/ae*")]}]
}

ael.Component("networking") {
    title = "Networking & I/O threads"
    statement = "Owns client lifecycle, RESP parsing, reply buffering, and I/O-thread barriers."
    uses = [ref.Component("event_loop", purpose = "Registers read/write callbacks on the reactor.")]
    binds = [impl.Bind {code = [impl.Glob("src/networking.c"), impl.Glob("src/connection.*")]}]
}

ael.Decision("threaded_io_not_execution") {
    title = "Threaded I/O without parallel execution"
    statement = "Use optional I/O threads only for socket reads, parsing, and reply writes behind main-loop barriers."
    rationale = "Socket syscalls dominate CPU at high connection counts; keeping command execution on the main loop preserves lock-free atomicity."
    rejected_alternatives = {
        per_thread_event_loops = "Separate loops per thread would require cross-thread command handoff and locks on the client list."
    }
    affects = [ref.Component("event_loop"), ref.Component("networking")]
}
```

An edit in `src/ae.c` pulls in the networking layer:

```c
#include "connection.h"

int aeProcessEvents(void) {
    connClose();
    return 0;
}
```

`ael check` names the violated boundary, explains the decision behind it, and suggests a fix.

```console
$ ael check
ael check: 3 entities | 0 active changes | 1 error, 0 warnings
coverage:  3/3 public C symbols covered by component ownership or explicit anchors
[ERROR] arch/forbidden-dep  src/ae.c:1: `src/ae.c` (component.event_loop) imports `connection.h` (component.networking), which is forbidden by `component.event_loop` [per: decision.threaded_io_not_execution]
  fix: Eliminate the direct `uses`, `calls`, `reads`, `writes`, or source import into the forbidden component, routing through an allowed intermediary if needed.
  ask: Escalate if the dependency is structurally required and a `forbids` edge or `Change` waiver must be revised.
why: decision.threaded_io_not_execution — Use optional I/O threads only for socket reads, parsing, and reply writes behind main-loop barriers. Socket syscalls dominate CPU at high connection counts; keeping command execution on the main loop preserves lock-free atomicity.
Explain a rule with ael doc <rule>.
$ echo $?
1
```

<details>
<summary>What an agent sees before editing (<code>ael contract src/ae.c</code>)</summary>

```console
$ ael contract src/ae.c
# Edit contract: src/ae.c

owner `component.event_loop` (`src/ae*`) | source | boundaries enforced

## This file
No file-local bindings.

## Its component
- Must not import `component.networking` (per decision.threaded_io_not_execution)

**Decisions**
- `decision.threaded_io_not_execution` — Threaded I/O without parallel execution — Use optional I/O threads only for socket reads, parsing, and reply writes behind main-loop barriers.

Expand with `ael inspect --full decision.threaded_io_not_execution`.

Run bound tests separately, then `ael check`.
```

</details>

Editing `.ael/` to silence the error fails too. See [Trust model](#trust-model).

## How it works

The day-to-day loop is three commands:

1. **Orient before editing:** `ael contract <file>` prints the component owner, forbidden imports, governing decisions, and verifiers for that file.
2. **Verify after editing:** `ael check` validates `.ael/` and compares it against your source ASTs deterministically.
3. **Pin and review changes:** `ael pin` updates `.ael/ael.pins` when pinned signatures or bound tests intentionally change; CI reports the differences for code owners to review.

### Spec layers

Layers import strictly downward, keeping the core small while letting any repository add domain rules without forking AEL:

```text
┌────────────────────────────────────────────────────────────────────────────┐
│  Extensions   .ael/ext/*.k                                                 │
│  Repo-local subclasses of core kinds with compile-time `check:` rules      │
└────────────────────────────────────────────────────────────────────────────┘
┌───────────────────────┐ ┌───────────────────────┐ ┌────────────────────────┐
│  Packs                │ │  Bindings             │ │  Change                │
│  packs.security       │ │  ael.impl             │ │  ael.change            │
│  Opt-in domain        │ │  Globs, files, AST    │ │  Multi-PR migrations,  │
│  modules in kcl.mod   │ │  symbols & verifiers  │ │  deprecations, waivers │
└───────────────────────┘ └───────────────────────┘ └────────────────────────┘
┌────────────────────────────────────────────────────────────────────────────┐
│  Core   ael                                                                │
│  Context (`System`, `Term`) + 11 core kinds across the four facets         │
└────────────────────────────────────────────────────────────────────────────┘
┌────────────────────────────────────────────────────────────────────────────┐
│  Base   ael.base                                                           │
│  Shared fields (Documented, Entity) and typed Refs                         │
└────────────────────────────────────────────────────────────────────────────┘
```

| Layer | Primitives | Role |
| --- | --- | --- |
| **Context** | `System`, `Term` | Optional, anonymous system identity, scope, and canonical domain terms preceding the four facets. |
| **Intent** | `Requirement`, `Invariant` | What users, platforms and policies demand, the properties the system maintains, and the regimes they hold in. |
| **Architecture** | `Component`, `Extern`, `Interface`, `State` | Subsystems, dependencies outside the repository, dependency boundaries (`uses`, `forbids`), APIs, owned state. |
| **Behavior** | `Operation`, `Flow` | Entry points, `pre`/`post`/`errors`, flows. |
| **Reasoning** | `Decision`, `Tradeoff`, `Assumption` | Why the design exists, rejected alternatives, tensions, premises. |

See `ael doc overview` for `.ael/` directory layout and multi-file subsystem splitting.

## Trust model

Once `.ael/` is committed, it is read-only. Editing `.ael/` makes `ael check` exit `3` until explicitly accepted (via `[y/N]`, `ael check --allow-spec-edit`, or `git -c ael.allowSpecEdit=true commit`). Bound tests are protected the same way: changing one fails until `ael pin` rewrites `.ael/ael.pins`, which itself requires spec acceptance.

Local acceptance is self-declared. An agent with shell access can pass `--allow-spec-edit`. Real enforcement happens in review: run `ael check --allow-spec-edit --strict` in CI against the target branch's merge base, and protect `.ael/` and `.github/` with `CODEOWNERS`. Run `ael doc workflow` for the CI setup.

## Scope and limits

AEL checks only what is declared, bound, and statically observable:

- **Does not run tests.** AEL resolves and hashes bound verifiers; your test runner still executes them.
- **Does not prove prose.** `statement`, `pre`, and `post` are reviewed by people and agents, not formally proved.
- **AEL pins function signatures.** Editing the body alone passes unless covered by a bound test.
- **Static imports only.** Dependencies passed dynamically at runtime are not seen.
- **Anything unbound is unchecked.** An invariant with no `verifiers` binding is a sentence.

## Language support

Architecture modeling (`.ael/`), file-level bindings (`impl.File`, `impl.Glob`), and Git churn/co-change work in **any language**. Built-in language support adds static import boundaries, symbol resolution, and signature pinning:

| Language | Status | Coverage | Notes |
| --- | --- | --- | --- |
| **Rust** | Stable | Symbols, signatures, static imports | Macro-generated items may need file anchors |
| **TypeScript / JavaScript** | Stable | Symbols, signatures, static imports | ESM and workspace resolution |
| **C** | Stable | Symbols, signatures, static imports | Header and macro limitations |
| **Python** | Stable | Symbols, signatures, static imports | Enabled by default |
| **Go** | Stable | Symbols, signatures, static imports | Enabled by default |
| **Java** | Experimental | Symbols, signatures, static imports | Opt in with `lang:java` |
| **Solidity** | Experimental | Symbols, signatures, static imports | Opt in with `lang:solidity` |
| **C#** | Experimental | Symbols, signatures, static imports | Opt in with `lang:csharp` |
| **GDScript** | Experimental | Symbols, signatures, static imports | Opt in with `lang:gdscript` |
| **Luau** | Experimental | Symbols, signatures, static imports | Opt in with `lang:luau` |
| **CUDA** | Experimental | Symbols, signatures | Opt in with `lang:cuda` (no `#include` resolution) |
| **Elixir** | Experimental | Symbols, signatures, static imports | Opt in with `lang:elixir` |

To enable experimental languages, list their keys under `[ael]` in `.ael/kcl.mod`, for example `experimental = ["lang:java", "lang:csharp"]`.

Run `ael doc languages` for per-language import resolution and anchor rules.

## Documentation

- **Built-in CLI docs:** run `ael doc` for guides and full schema, rule, command, and language references.
- **Web docs:** [ael.sh/docs](https://ael.sh/docs) (same pages, searchable).
- [How AEL evolves](EVOLUTION.md) and the [Roadmap](https://github.com/0xff-ai/ael/discussions/87).
- **Community & examples:** [GitHub Discussions](https://github.com/0xff-ai/ael/discussions) and [0xff-ai/ael-examples](https://github.com/0xff-ai/ael-examples).

## Sponsors

Thanks to [Namespace](https://namespace.so/github-actions/?utm_source=oss&utm_campaign=ael) for sponsoring AEL's CI.

[![CI powered by Namespace](https://namespace.so/oss/badge.svg)](https://namespace.so/github-actions/?utm_source=oss&utm_campaign=ael)

## License

Apache-2.0. See [LICENSE](LICENSE).
