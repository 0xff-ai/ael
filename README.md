<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/og-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/og-light.png">
    <img alt="The AEL wordmark above the words Agentic Engineering Language, with bars in four colours labelled Intent, Architecture, Behavior, and Reasoning" src="assets/og-light.png" width="100%">
  </picture>
</p>

<h1 align="center">Agentic Engineering Language (AEL)</h1>

<p align="center">
  AEL is an open, machine-checked representation of a repository's intent, architecture, behavior, and reasoning that binds coding agents, so people and agents can work on fast-moving codebases with clarity and rigor.
</p>

<p align="center">
  <a href="#live-examples">Live examples</a> |
  <a href="#quick-start">Quick start</a> |
  <a href="#example">Example</a> |
  <a href="#how-it-works">How it works</a> |
  <a href="#trust-model">Trust model</a> |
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

AEL is versioned alongside the code itself, living under `.ael/`. You can think of it as a typed [KCL](https://kcl-lang.io) overlay where components, boundaries, invariants, and design decisions bind directly to code via file globs, AST symbols, `@ael-label` sections, and test verifiers.

- **Explore the system.** Open the Workbench (`ael serve`) to see the system map, forbidden dependencies, health checks, and spec side by side. Read decision history with `ael history` and review contract changes with `ael diff`.
- **Check for drift.** `ael check` compares the spec with syntax trees using zero LLM calls. It reports broken boundaries, changed signatures, missing anchors, and changes to bound tests.
- **Before an edit**, `ael contract <file>` shows your agent the rules and decisions that apply to that file.
- **Draft a spec with your agent.** `ael setup` installs guidance for drafting, revising, and working within a specification.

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

1. **Install AEL** on macOS or Linux with [Homebrew](https://github.com/0xff-ai/homebrew-tap) or npm.

   ```sh
   brew install 0xff-ai/tap/ael
   ```

   Or with npm:

   ```sh
   npm install -g @0xff-ai/ael
   ```

   Then run this inside any Git repository:

   ```sh
   ael setup
   ```

   `ael setup` scans your repository, initializes `.ael/kcl.mod`, installs the agent skills, summarizes what it found, and prints a ready-to-paste prompt for your coding agent. To run `ael check` automatically, install hooks separately with `ael hook install claude-code` or `ael hook install git-pre-commit`; for pi, `pi install npm:@0xff-ai/pi-ael` loads the same feedback as an extension.

2. **Hand the prompt to your coding agent.** Your agent drafts `.ael/` from the codebase, reconciles it against live imports and Git history (`ael vet`), and checks it (`ael check`).

3. **Open the Workbench** to inspect the system map, forbidden boundaries, and `.ael/` specs side by side, review what was drafted, and commit `.ael/`:

   ```sh
   ael serve
   ```

> Hooks invoke `ael` from `PATH`, so install it globally rather than running through `npx`.
>
> **Windows:** For a native x64 build, download the `ael-x86_64-pc-windows-msvc` artifact from a successful [CI run on main](https://github.com/0xff-ai/ael/actions/workflows/ci.yml?query=branch%3Amain), extract it, and run `.\ael.exe --version` in PowerShell. The [npm installer](https://github.com/0xff-ai/ael/issues/45) still requires WSL2 or a Linux devcontainer on Windows.

### Agent skills

Start with `ael setup`. If your CLI predates the `ael skill` command, setup installs the bundled skill automatically. Run `ael doc` for your installed version.

On builds with skill management, run `ael skill list` anywhere. Use `ael skill show init` for the first meaningful specification, `ael skill show edit` to revise or review one, and `ael skill show code` to implement changes under existing contracts. Each command prints the complete workflow shipped with your CLI.

`ael skill install` refreshes all three skills under `.agents/skills/` and also under `.claude/skills/` when the project has `CLAUDE.md` or `.claude/`. Use `--all` for both. Setup accepts `--skills auto|all|none` and defaults to `auto`. Hooks are managed separately.

Review changes with `ael skill install --dry-run` or `ael skill uninstall --dry-run`. Installation retires an unchanged legacy `ael` skill only after all three replacements are in place. Uninstall removes only unchanged AEL-managed project copies. Edited and externally managed files stay in place. Run `ael doctor` to find conflicts or a legacy global Claude skill that needs manual review.

<details>
<summary>Other install methods (shell script, build from source, manual setup)</summary>

**Shell installer:**

```sh
curl -fsSL https://ael.sh | sh
```

**Externally managed agent skills:** `npx skills add 0xff-ai/ael`

**From source** (requires Rust 1.95+ and [Bun](https://bun.sh) for the embedded Workbench UI):

```sh
git clone https://github.com/0xff-ai/ael.git && cd ael
bun install --cwd ui && bun run --cwd ui build
cargo install --path crates/ael-cli
```

**Manual setup:** run `ael doc onboarding` for the manual workflow and `ael doc authoring` for risk tiers and entity sizing.

</details>

## Example

A minimal slice from [Redis's spec](https://ael.sh/w/redis) in `.ael/system.k` keeps the `ae` event loop strictly below the networking layer and records why:

```kcl
import ael
import ael.impl
import ael.ref

ael.Component("event_loop") {
    title = "AE event loop"
    statement = "Portable epoll/kqueue/select reactor driving all file and timer events."
    forbids = [
        ael.Forbid(ref.component("networking")) { per = [ref.decision("threaded_io_not_execution")] }
    ]
}

ael.Component("networking") {
    title = "Networking & I/O threads"
    statement = "Owns client lifecycle, RESP parsing, reply buffering, and I/O-thread barriers."
    uses = [ael.Use(ref.component("event_loop")) { purpose = "Registers read/write callbacks on the reactor." }]
}

ael.Decision("threaded_io_not_execution") {
    title = "Threaded I/O without parallel execution"
    statement = "Use optional I/O threads only for socket reads, parsing, and reply writes behind main-loop barriers."
    rationale = "Socket syscalls dominate CPU at high connection counts; keeping command execution on the main loop preserves lock-free atomicity."
    rejected_alternatives = {
        per_thread_event_loops = "Separate loops per thread would require cross-thread command handoff and locks on the client list."
    }
    governs = [ref.component("event_loop"), ref.component("networking")]
}

impl.Bind(ref.component("event_loop")) { owns = [impl.glob("src/ae*")] }
impl.Bind(ref.component("networking")) { owns = [impl.glob("src/networking.c"), impl.glob("src/connection.*")] }
```

An edit in `src/ae.c` pulls in the networking layer:

```c
#include "connection.h"

int aeProcessEvents(void) {
    connClose();
    return 0;
}
```

`ael check` fails immediately, naming the violated boundary, the decision behind it, and the already-rejected alternative:

```console
$ ael check
ael check: 3 entities | 0 active changes | 1 errors, 0 warnings
coverage:  3/3 public C symbols covered by component ownership or explicit anchors (100%)
  [ERROR] arch/forbidden-dep: `src/ae.c` (component.event_loop) imports `connection.h` (component.networking), which is forbidden by `component.event_loop` [per: decision.threaded_io_not_execution] (src/ae.c:1)
    decision decision.threaded_io_not_execution: Use optional I/O threads only for socket reads, parsing, and reply writes behind main-loop barriers.
      rationale: Socket syscalls dominate CPU at high connection counts; keeping command execution on the main loop preserves lock-free atomicity.
      rejected_alternatives: per_thread_event_loops: Separate loops per thread would require cross-thread command handoff and locks on the client list.
    fix_in_code: Eliminate the direct `uses`, `calls`, `reads`, `writes`, or source import into the forbidden component, routing through an allowed intermediary if needed.
    escalate_hint: Escalate if the dependency is structurally required and a `forbids` edge or `Change` waiver must be revised. Do not re-propose already-rejected alternatives: per_thread_event_loops.
    doc: ael doc arch/forbidden-dep
$ echo $?
1
```

<details>
<summary>What an agent sees before editing (<code>ael contract src/ae.c</code>)</summary>

```console
$ ael contract src/ae.c
# Edit contract: src/ae.c

owner `component.event_loop` (`src/ae*`) | source | boundaries enforced
- !IMPORT `component.networking` (by component.event_loop, per decision.threaded_io_not_execution)

## Verify after editing
No verifier covers this file or its component.

Decision: `decision.threaded_io_not_execution` (via `component.event_loop`)
```

</details>

Editing `.ael/` to silence the error fails too. See [Trust model](#trust-model).

## How it works

The day-to-day loop is three commands:

1. **Orient before editing:** `ael contract <file>` prints the component owner, forbidden imports, governing decisions, and verifiers for that file.
2. **Verify after editing:** `ael check` validates `.ael/` and compares it against your source ASTs deterministically.
3. **Lock and review changes:** `ael lock` updates `.ael/ael.lock` when locked signatures or bound tests intentionally change; CI reports the differences for code owners to review.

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
│  Opt-in domain        │ │  Globs, AST symbols,  │ │  Multi-PR migrations,  │
│  modules in kcl.mod   │ │  labels & verifiers   │ │  deprecations, waivers │
└───────────────────────┘ └───────────────────────┘ └────────────────────────┘
┌────────────────────────────────────────────────────────────────────────────┐
│  Core   ael                                                                │
│  13 core kinds across Intent, Architecture, Behavior, and Reasoning        │
└────────────────────────────────────────────────────────────────────────────┘
┌────────────────────────────────────────────────────────────────────────────┐
│  Base   ael.base                                                           │
│  Shared fields (Documented, Entity), typed Refs, ConfigGate, and Bound     │
└────────────────────────────────────────────────────────────────────────────┘
```

| Facet | Primitives | Role |
| --- | --- | --- |
| **Intent** | `Requirement`, `Constraint`, `Invariant`, `Measure` | What the system delivers, external limits, invariants, measured bounds. |
| **Architecture** | `Component`, `Interface`, `State` | Subsystems, dependency boundaries (`uses`, `forbids`), APIs, owned state. |
| **Behavior** | `Operation`, `Flow`, `Config` | Entry points, `pre`/`post`/`errors`, runtime effects, flows, feature gates. |
| **Reasoning** | `Decision`, `Tradeoff`, `Assumption` | Why the design exists, rejected alternatives, tensions, premises. |

See `ael doc overview` for `.ael/` directory layout and multi-file subsystem splitting.

## Trust model

Once `.ael/` is committed, it is read-only. Editing `.ael/` makes `ael check` exit `3` until explicitly accepted (via `[y/N]`, `ael check --allow-spec-edit`, or `git -c ael.allowSpecEdit=true commit`). Bound tests are protected the same way: changing one fails until `ael lock` rewrites `.ael/ael.lock`, which itself requires spec acceptance.

Local acceptance is self-declared. An agent with shell access can pass `--allow-spec-edit`. Real enforcement happens in review: run `ael check --allow-spec-edit --strict` in CI against the target branch's merge base, and protect `.ael/` and `.github/` with `CODEOWNERS`. Run `ael doc workflow` for the CI setup.

## Scope and limits

AEL checks only what is declared, bound, and statically observable:

- **Does not run tests.** AEL resolves and hashes bound verifiers; your test runner still executes them.
- **Does not prove prose.** `statement`, `pre`, and `post` are reviewed by people and agents, not formally proved.
- **Locks signatures, not bodies.** Editing a locked function's body passes unless covered by `@ael-label` or a bound test.
- **Static imports only.** Dependencies passed dynamically at runtime are not seen.
- **Anything unbound is unchecked.** An invariant with no `verified_by` binding is a sentence.

## Language support

Architecture modeling (`.ael/`), file-level bindings (`impl.file`, `impl.glob`), `@ael-label` sections, and Git churn/co-change work in **any language**. Built-in language support adds static import boundaries, symbol resolution, and signature locking:

| Language | Coverage | Notes |
| --- | --- | --- |
| **Rust** | Symbols, signatures, static imports | Macro-generated items may need file anchors |
| **TypeScript / JavaScript** | Symbols, signatures, static imports | ESM and workspace resolution |
| **C** | Symbols, signatures, static imports | Header and macro limitations |
| **Python** | Symbols, signatures, static imports | Experimental, enabled by default |
| **Go** | Symbols, signatures, static imports | Experimental, enabled by default |

Run `ael doc languages` for per-language import resolution and anchor rules.

## Documentation

- **Built-in CLI docs:** run `ael doc` for guides and full schema, rule, command, and language references.
- **Web docs:** [ael.sh/docs](https://ael.sh/docs) (same pages, searchable).
- [How AEL evolves](EVOLUTION.md) and the [Roadmap](https://github.com/0xff-ai/ael/discussions/87).
- **Community & examples:** [GitHub Discussions](https://github.com/0xff-ai/ael/discussions) and [0xff-ai/ael-examples](https://github.com/0xff-ai/ael-examples).

## License

Apache-2.0. See [LICENSE](LICENSE).
