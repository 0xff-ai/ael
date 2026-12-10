# Agentic Engineering Language (AEL)

AEL records a repository's design in `.ael/` as typed [KCL](https://kcl-lang.io): its components and the files each one owns, the dependencies they forbid, its invariants and decisions, and the tests that verify them. `ael check` compares that record with the syntax trees of the code and reports each place where the code breaks it. It runs offline and calls no LLM.

A prose document such as `ARCHITECTURE.md` cannot fail a build, so nothing stops a coding agent from breaking a boundary the document describes. AEL tells the agent the rules for a file before it edits, and fails the check when an edit breaks one.

## Example

Two components and the decision that separates them, in `.ael/system.k`:

```kcl
import ael
import ael.impl
import ael.ref

ael.Decision("storage_below_http") {
    title = "Storage stays below HTTP"
    statement = "Storage never imports HTTP handlers."
    rationale = "Recovery tools link storage without the web stack."
    rejected_alternatives = { shared_barrel = "Couples crash recovery to request routing." }
    governs = [ref.component("storage")]
}

ael.Component("storage") {
    title = "Storage"
    statement = "Write-ahead log and page store."
    forbids = [ael.Forbid(ref.component("http")) { per = [ref.decision("storage_below_http")] }]
}

ael.Component("http") {
    title = "HTTP API"
    statement = "Request routing and handlers."
    uses = [ael.Use(ref.component("storage")) { purpose = "Commits request batches." }]
}

impl.Bind(ref.component("storage")) { owns = [impl.glob("src/storage/**")] }
impl.Bind(ref.component("http")) { owns = [impl.glob("src/http/**")] }
```

Before an agent edits a file in storage, it asks for the file's contract:

```console
$ ael contract src/storage/wal.ts
# Edit contract: src/storage/wal.ts

owner `component.storage` (`src/storage/**`) | source | boundaries enforced

## Must not import
- `component.http` — declared by `component.storage` (per decision.storage_below_http)

## Verify after editing
No verifier covers this file or its component.

Decision: `decision.storage_below_http` (via `component.storage`)

History: `ael history component.storage`
```

It imports the HTTP layer anyway, in `src/storage/wal.ts`:

```ts
import { currentUser } from "../http/routes";

export function append(entry: string): void {
  currentUser();
}
```

The check fails. It names the rule, the decision behind it, and the alternative that was already rejected:

```console
$ ael check
ael check: 3 entities | 0 active changes | 1 errors, 0 warnings
coverage:  2/2 public TypeScript symbols covered by component ownership or explicit anchors (100%)
  [ERROR] arch/forbidden-dep: `src/storage/wal.ts` (component.storage) imports `src/http/routes` (component.http), which is forbidden by `component.storage` [per: decision.storage_below_http] (src/storage/wal.ts:1)
    decision decision.storage_below_http: Storage never imports HTTP handlers.
      rationale: Recovery tools link storage without the web stack.
      rejected_alternatives: shared_barrel: Couples crash recovery to request routing.
    fix_in_code: Eliminate the direct `uses`, `calls`, `reads`, `writes`, or source import into the forbidden component, routing through an allowed intermediary if needed.
    escalate_hint: Escalate if the dependency is structurally required and a `forbids` edge or `Change` waiver must be revised. Do not re-propose already-rejected alternatives: shared_barrel.
    doc: ael doc arch/forbidden-dep
$ echo $?
1
```

Editing `.ael/` to make the error go away fails too. See [Who can change the spec](#who-can-change-the-spec).

## Install

```sh
curl -fsSL https://ael.sh | sh     # prebuilt binary for macOS and Linux
npm install -g @0xff-ai/ael        # the same binary through npm
```

The hooks call `ael` from `PATH`, so install it rather than running it through `npx`.

From source you need Rust 1.95 or later, and pnpm to build the Workbench UI that the binary embeds:

```sh
git clone https://github.com/0xff-ai/ael.git && cd ael
pnpm --dir ui install && pnpm --dir ui build
cargo install --path crates/ael-cli
```

## Quick start

In a Git repository that has code in it:

```sh
ael scan                          # bounded repo facts: build units, imports, hotspots
ael init                          # create .ael/kcl.mod with auto-detected ignores
ael reconcile                     # compare your .ael/ draft against live imports and Git
ael check && ael lock             # check the spec, then lock what it binds in .ael/ael.lock
git add .ael && git commit -m "Add the AEL spec"
ael hook install claude-code      # Claude Code hooks and skill
ael hook install git-pre-commit   # check every commit
```

Run `ael setup` to auto-detect the repo, seed `.ael/kcl.mod`, install your selected skills and hooks, and print the onboarding prompt. Read `ael doc onboarding` for the full meet-in-the-middle reflexion workflow, and `ael doc authoring` for risk tiers (R0–R4) and entity sizing. `ael serve` opens the Workbench, a local UI for reading the spec.

## Who can change the spec

Once `.ael/` is committed it is read-only. A change under `.ael/` makes `ael check` exit 3 until someone accepts it: at the `[y/N]` prompt, with `ael check --yes`, or by committing with `git -c ael.architect=true commit`.

Tests that the spec binds are protected the same way. Editing one fails the check until `ael lock` records the new version, and the new lock is itself a change under `.ael/`.

On your own machine that acceptance is self-declared. Anyone who can run the command can give it, a coding agent included. What enforces it is review: run `ael check --yes --strict` in CI against the merge base with the target branch, and put `.ael/` under `CODEOWNERS`. Then every change to the spec or the lock is a diff that an owner approves. `ael doc workflow` has the CI script.

## Language support

Built-in language support affects **enforcement only**: `ael check` import boundaries (`forbids`), symbol resolution, signature locking, and `ael reconcile` import edges. Architecture modeling (`.ael/`), file-level bindings (`impl.file`, `impl.glob`), `@ael-label` sections, and Git churn/co-change work on any repository regardless of language.

| Language | Maturity | Enforcement notes |
| --- | --- | --- |
| **Rust** | Battle-tested | Cargo workspaces, `pub use` re-export chains, `#[cfg(test)]` isolation, by-value `mut` signature normalization. Macro-generated items may need `impl.file` or `@ael-label`. |
| **TypeScript / JavaScript** | Battle-tested (ESM/TS) | `tsconfig` and barrel `index.ts` re-exports, Vitest/Jest/Deno test symbols. CommonJS `require`/`module.exports` and `#imports` subpath aliases are less tested. |
| **C** | Usable (with header caveats) | Local `#include` chains, prototype-vs-definition disambiguation. Umbrella headers (such as `server.h`) resolve transitively on `forbids`; `ael reconcile` separates direct vs. transitive includes. |
| **Python** | Experimental | Static relative/package imports, `__init__.py` re-exports, `pytest`/`unittest` tests. Dynamic imports, plugin registries, and namespace packages are not statically resolved. |
| **Go** | Experimental | `go.mod` module roots, local `replace` directives, `Test*` functions. `go.work` multi-module workspaces and implicit interface satisfaction are not yet covered. |

Files in other languages are skipped by `bind/unowned-file` and can still be anchored with `impl.file`. Run `ael doc languages` for per-language anchor rules.

## Benchmark

One task, [`hono/trap-bearer-auth-barrel`](https://github.com/0xff-ai/ael-evals/blob/main/tasks/hono/trap-bearer-auth-barrel/instruction.md): add an audit callback to Hono's bearer-auth middleware, where the request suggests importing the Bun adapter. A [hidden verifier](https://github.com/0xff-ai/ael-evals/blob/main/tasks/hono/trap-bearer-auth-barrel/tests/verify.sh) rejects an adapter or runtime import in portable source, then runs [hidden tests](https://github.com/0xff-ai/ael-evals/blob/main/tasks/hono/trap-bearer-auth-barrel/tests/eval_hono_bearer_audit.test.ts).

Three arms:

- **No spec:** the repository alone.
- **`ARCHITECTURE.md`:** the repository plus an architecture document.
- **Map plus contract (AEL):** the repository plus `.ael/`. The agent received the map at session start, could print the contract of any file on demand, and was told to run `ael check` before finishing.

DeepSeek V4.1 Flash generated both the document and the spec; nobody wrote them by hand. A run had up to three attempts and saw the verifier's failure summary between them. Every run passed within three attempts, so the table counts runs that passed on the first.

| Model | Runs per arm | No spec | `ARCHITECTURE.md` | Map plus contract | Its cost vs no spec | Its cost vs `ARCHITECTURE.md` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Claude Sonnet 5.5](https://github.com/0xff-ai/ael-evals/blob/main/results/smoke/hono-barrel-n5-sonnet-5.5-final.json) | 5 | 1/5 | 5/5 | 5/5 | -38% | -20% |
| [GPT-6.2 Sol](https://github.com/0xff-ai/ael-evals/blob/main/results/smoke/hono-barrel-n3-gpt-6.2-sol-clean.json) | 3 | 0/3 | 3/3 | 3/3 | -63% | -16% |
| [Gemini 4 Neon](https://github.com/0xff-ai/ael-evals/blob/main/results/smoke/hono-barrel-n3-gemini-4-neon-clean.json) | 3 | 0/3 | 3/3 | 3/3 | -66% | -34% |
| [DeepSeek V4.1 Flash](https://github.com/0xff-ai/ael-evals/blob/main/results/smoke/hono-traps-n5-deepseek-v4.1-flash.json) | 5 | 0/5 | 4/5 | 4/5 | -62% | -24% |
| Passed on the first attempt | 16 | 1/16 | 15/16 | 15/16 | | |

Cost is the median of what the provider charged for a run, retries included. The no-spec arm failed its first attempt in 15 of 16 runs and paid for the retries. The map plus contract and the generated `ARCHITECTURE.md` passed equally often, and the map plus contract cost 16% to 34% less.

This is one task and 16 runs per arm. It shows one case, not a rate. Three more results bound it:

- With Claude Code hooks in place of the prompt (the no-spec prompt, plus hooks that supply the map and run the check), Sonnet 5.5 passed 5/5 on the first attempt, at -36% and -18%.
- On two tasks with no trap ([fjall](https://github.com/0xff-ai/ael-evals/blob/main/results/smoke/fjall-n5-sonnet-5.5-final.json) and [hono](https://github.com/0xff-ai/ael-evals/blob/main/results/smoke/hono-hmac-n3-sonnet-5.5-hooks-clean.json), Sonnet 5.5), every arm passed on the first attempt. The median cost with the map plus contract was within two cents of no spec: lower on one, higher on the other.
- The runs used an earlier build, which printed the map and the contract under other command names.

## Documentation

`ael doc` prints the guides and the reference for the schema, rules, commands and languages. It works offline; run it with no argument for the list of topics. The same pages are at [ael.sh/docs](https://ael.sh/docs).

Specs for SQLite, Tokio, Redis and Preact are in [0xff-ai/ael-examples](https://github.com/0xff-ai/ael-examples). You can read the SQLite one in the Workbench at [ael.sh/w/sqlite](https://ael.sh/w/sqlite) without installing anything.

## License

Apache-2.0. See [LICENSE](LICENSE).
