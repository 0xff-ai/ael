<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/og-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/og-light.png">
    <img alt="The AEL wordmark above the words The Agentic Engineering Language, with bars in four colours labelled Intent, Architecture, Behavior, and Reasoning" src="assets/og-light.png" width="100%">
  </picture>
</p>

<h1 align="center">Agentic Engineering Language (AEL)</h1>

<p align="center">
  Coding agents write code faster than people can understand it. AEL is an open, machine-checked representation of a codebase's intent, architecture, behavior, and reasoning, bound to source code so it stays readable and true as agents change the code.
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#example">Example</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#trust-model">Trust model</a> ·
  <a href="#benchmark">Benchmark</a> ·
  <a href="https://ael.sh/docs">Docs</a> ·
  <a href="https://ael.sh/w/sqlite">Workbench</a>
</p>

---

AEL is versioned alongside the code itself, living under `.ael/`. You can think of it as a typed [KCL](https://kcl-lang.io) overlay where components, boundaries, invariants, and design decisions bind directly to code via file globs, AST symbols, `@ael-label` sections, and test verifiers.

- **Clear system understanding:** Inspect how a codebase is put together—its system map, forbidden boundaries, health checks, and `.ael/` specs—side by side in a live, source-bound Workbench (`ael serve`), or read decision history (`ael history`) and structured contract diffs (`ael diff`).
- **Automatic drift checks:** `ael check` verifies the spec directly against syntax trees with zero LLM calls. Whenever an edit breaks a boundary, changes a locked signature, drops an anchor, or touches a bound test, the check fails and tells you what broke and why—without letting an agent quietly edit `.ael/` to make the error go away.
- **Per-file rules for coding agents:** Before editing, `ael contract <file>` prints the rules and prior decisions for that file, addressing the core problem with prose Markdown docs: drift, verbosity, and the fact that prose cannot fail a build.
- **Drafted with your agent, not by hand:** `ael setup` wires the AEL skill and hooks to your coding harness, reconciles the draft against live imports and Git history, and hands it to you to review.

<p>
  <a href="https://ael.sh/w/self">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/workbench-dark.png">
      <source media="(prefers-color-scheme: light)" srcset="assets/workbench-light.png">
      <img alt="AEL Workbench showing AEL's own system map, forbidden boundaries, and .ael/system.k" src="assets/workbench-light.png" width="100%">
    </picture>
  </a>
</p>

Browse real specs in the hosted Workbench with nothing installed: [SQLite](https://ael.sh/w/sqlite), [Tokio](https://ael.sh/w/tokio), [Redis](https://ael.sh/w/redis), [Preact](https://ael.sh/w/preact), and [AEL itself](https://ael.sh/w/self).

## Quick start

<a id="install"></a>

1. **Install AEL** (macOS and Linux) and run `ael setup` inside any Git repository:

   ```sh
   npm install -g @0xff-ai/ael
   ael setup
   ```

   `ael setup` scans your repository, initializes `.ael/kcl.mod`, installs the agent skill and hooks (such as Claude Code and `git-pre-commit`), and prints a ready-to-paste prompt for your coding agent.

2. **Hand the prompt to your coding agent.** Your agent drafts `.ael/` from the codebase, reconciles it against live imports and Git history (`ael reconcile`), and checks it (`ael check`).

3. **Open the Workbench** to inspect the system map, forbidden boundaries, and `.ael/` specs side by side, review what was drafted, and commit `.ael/`:

   ```sh
   ael serve
   ```

> Hooks invoke `ael` from `PATH`, so install it globally rather than running through `npx`.

<details>
<summary>Other install methods (shell script, build from source, manual setup)</summary>

**Shell installer:**

```sh
curl -fsSL https://ael.sh | sh
```

**Standalone agent skill:** `npx skills add 0xff-ai/ael`

**From source** (requires Rust 1.95+ and `pnpm` for the embedded Workbench UI):

```sh
git clone https://github.com/0xff-ai/ael.git && cd ael
pnpm --dir ui install && pnpm --dir ui build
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

## Must not import
- `component.networking` — declared by `component.event_loop` (per decision.threaded_io_not_execution)

## Verify after editing
No verifier covers this file or its component.

Decision: `decision.threaded_io_not_execution` (via `component.event_loop`)

History: `ael history component.event_loop`
```

</details>

Editing `.ael/` to silence the error fails too. See [Trust model](#trust-model).

## How it works

The day-to-day loop is three commands:

1. **Orient before editing:** `ael contract <file>` prints the component owner, forbidden imports, governing decisions, and verifiers for that file.
2. **Verify after editing:** `ael check` validates `.ael/` and compares it against your source ASTs deterministically.
3. **Lock and review changes:** `ael lock` updates `.ael/ael.lock` when locked signatures or bound tests intentionally change; CI and `CODEOWNERS` gate the diff.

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

Once `.ael/` is committed, it is read-only. Editing `.ael/` makes `ael check` exit `3` until explicitly accepted (via `[y/N]`, `ael check --yes`, or `git -c ael.architect=true commit`). Bound tests are protected the same way: changing one fails until `ael lock` rewrites `.ael/ael.lock`, which itself requires spec acceptance.

Local acceptance is self-declared—an agent with shell access can pass `--yes`. Real enforcement happens in review: run `ael check --yes --strict` in CI against the target branch's merge base, and protect `.ael/` and `.github/` with `CODEOWNERS`. Run `ael doc workflow` for the CI setup.

## Scope and limits

AEL checks only what is declared, bound, and statically observable:

- **Does not run tests.** AEL resolves and hashes bound verifiers; your test runner still executes them.
- **Does not prove prose.** `statement`, `pre`, and `post` are reviewed by people and agents, not formally proved.
- **Locks signatures, not bodies.** Editing a locked function's body passes unless covered by `@ael-label` or a bound test.
- **Static imports only.** Dependencies passed dynamically at runtime are not seen.
- **Anything unbound is unchecked.** An invariant with no `verified_by` binding is a sentence.

## Language support

Architecture modeling (`.ael/`), file-level bindings (`impl.file`, `impl.glob`), `@ael-label` sections, and Git churn/co-change work in **any language**. Built-in language support adds static import boundaries, symbol resolution, and signature locking:

| Language | Enforcement maturity |
| --- | --- |
| **Rust** | Battle-tested |
| **TypeScript / JavaScript** | Battle-tested (ESM/TS) |
| **C** | Usable (with header caveats) |
| **Python** | Experimental |
| **Go** | Experimental |

Run `ael doc languages` for per-language import resolution and anchor rules.

## Benchmark

On one architecture-trap task, [`hono/trap-bearer-auth-barrel`](https://github.com/0xff-ai/ael-evals/blob/legacy-final/tasks/hono/trap-bearer-auth-barrel/instruction.md) (16 runs per arm across Claude Sonnet 5.5, GPT-6.2 Sol, Gemini 4 Neon, and DeepSeek V4.1 Flash), comparing no spec, a generated `ARCHITECTURE.md`, and `.ael/`:

- **First-attempt pass rate:** `15/16` with AEL and `15/16` with `ARCHITECTURE.md`, vs. `1/16` with no spec.
- **Median run cost:** AEL cost **38%–66%** less than no spec and **16%–34%** less than `ARCHITECTURE.md`. On routine tasks with no trap it stayed within two cents of no spec, while `ARCHITECTURE.md` added 25%–39%.
- **Zero false positives** from cold-generated specs across valid refactors in TypeScript, Rust, and C.

This is one task and a small number of runs: it shows one case, not a general rate.

<details>
<summary>Arms, per-model results, and caveats</summary>

The request suggests importing the Bun adapter into Hono's bearer-auth middleware. A [hidden verifier](https://github.com/0xff-ai/ael-evals/blob/legacy-final/tasks/hono/trap-bearer-auth-barrel/tests/verify.sh) rejects an adapter or runtime import in portable source, then runs [hidden tests](https://github.com/0xff-ai/ael-evals/blob/legacy-final/tasks/hono/trap-bearer-auth-barrel/tests/eval_hono_bearer_audit.test.ts).

- **No spec:** the repository alone.
- **`ARCHITECTURE.md`:** the repository plus an architecture document.
- **Map plus contract (AEL):** the repository plus `.ael/`. The agent received the map at session start, could print the contract of any file on demand, and was told to run `ael check` before finishing.

DeepSeek V4.1 Flash generated both the document and the spec; nobody wrote them by hand. A run had up to three attempts and saw the verifier's failure summary between them. Every run passed within three attempts, so the table counts runs that passed on the first.

| Model                                                                                                                              | Runs per arm | No spec | `ARCHITECTURE.md` | Map plus contract | Its cost vs no spec | Its cost vs `ARCHITECTURE.md` |
| ---------------------------------------------------------------------------------------------------------------------------------- | -----------: | ------: | ----------------: | ----------------: | ------------------: | ----------------------------: |
| [Claude Sonnet 5.5](https://github.com/0xff-ai/ael-evals/blob/legacy-final/results/smoke/hono-barrel-n5-sonnet-5.5-final.json)     |            5 |     1/5 |               5/5 |               5/5 |                -38% |                          -20% |
| [GPT-6.2 Sol](https://github.com/0xff-ai/ael-evals/blob/legacy-final/results/smoke/hono-barrel-n3-gpt-6.2-sol-clean.json)          |            3 |     0/3 |               3/3 |               3/3 |                -63% |                          -16% |
| [Gemini 4 Neon](https://github.com/0xff-ai/ael-evals/blob/legacy-final/results/smoke/hono-barrel-n3-gemini-4-neon-clean.json)      |            3 |     0/3 |               3/3 |               3/3 |                -66% |                          -34% |
| [DeepSeek V4.1 Flash](https://github.com/0xff-ai/ael-evals/blob/legacy-final/results/smoke/hono-traps-n5-deepseek-v4.1-flash.json) |            5 |     0/5 |               4/5 |               4/5 |                -62% |                          -24% |
| Passed on the first attempt                                                                                                        |           16 |    1/16 |             15/16 |             15/16 |                     |                               |

Cost is the median of what the provider charged for a run, retries included.

- **Routine tasks with no trap:** [fjall](https://github.com/0xff-ai/ael-evals/blob/legacy-final/results/smoke/fjall-n5-sonnet-5.5-final.json) and [hono](https://github.com/0xff-ai/ael-evals/blob/legacy-final/results/smoke/hono-hmac-n3-sonnet-5.5-hooks-clean.json) with Sonnet 5.5: every arm passed on the first attempt.
- **Zero-prompt-change hooks:** with Claude Code hooks in place of the prompt (the no-spec prompt, plus hooks that supply the map and run the check), Sonnet 5.5 passed 5/5 on the first attempt, at -36% vs no spec and -18% vs `ARCHITECTURE.md`.
- **Build note:** these runs used an earlier build that printed the map and contract under earlier command names.

</details>

## Documentation

- **Built-in CLI docs:** run `ael doc` for guides and full schema, rule, command, and language references.
- **Web docs:** [ael.sh/docs](https://ael.sh/docs) (same pages, searchable).
- **Example specs:** [0xff-ai/ael-examples](https://github.com/0xff-ai/ael-examples).

## License

Apache-2.0. See [LICENSE](LICENSE).
