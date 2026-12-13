# Brownfield onboarding

An AEL spec is a set of automated fitness functions and edit contracts—not a mirror of directories or an inventory of functions. Every entity in `.ael/` must protect against a plausible future PR breaking something costly.

## Meet-in-the-middle reflexion loop

Never start by copying folders into components or turning observed one-way imports into `forbids`.

1. **Form a top-down hypothesis first (C4 context & containers).** Read READMEs, design docs/ADRs, build manifests, deploy units, entrypoints, `CODEOWNERS`, and CI workflows. Write down your proposed conceptual components, intended dependency directions, and suspected high-risk paths, noting the source for each.
2. **Gather bounded bottom-up facts.** Run `ael scan` (always bounded; pass `--path` and `--limit`, and use `--group-by file` on flat directories such as C repos). Follow truncated tables with `--section <name> --offset <N>`. Use `ael scan --jsonl` if you want custom `jq`/script slicing.
3. **Write an ownership-only draft.** Run `ael init` if `.ael/kcl.mod` is missing, then author `.ael/system.k` with your conceptual components and `owns` globs (plus `[ael] ignore` for vendored/generated files). Group related subsystems under parent `Component`s (`parent = ref.component(...)`; no `owns` needed on parents; children inherit `forbids` and may set `visibility = "internal"`). Never invent catch-all components like `other` or `root` owning `src/**`.
4. **Reconcile in the middle.** Run `ael reconcile`. Inspect every divergence (undeclared import), absence (unobserved `uses`), unowned prefix, cycle, and cross-boundary Git co-change pair. For each divergence decide:
   - *Intended:* add `uses` with a concrete `purpose`. Name the interface in `via` when you can trace the crossing to an interface the provider implements.
   - *Accidental debt:* record it; if enforcing a `forbids` boundary while migrating, add a waiver in `.ael/changes/<slug>.k` (`import ael.change`, `Waiver { rule = "arch/forbidden-dep", scope, reason }`).
   - *Wrong boundary:* redraw components and re-run `ael reconcile`.
5. **Add `forbids` only from stated intent.** An observed one-way import edge is evidence, not intent. Every `forbids` needs a concrete `reason` or governing `Decision`.
6. **Deepen by risk (R0–R4).** Start with a costly change suggested by Git hotspots, co-change or trust boundaries. Follow `ael doc authoring`. Trace the success path, alternative configurations and failures before promising an outcome. Check callers and Go implicit interfaces with the LSP when available.
7. **Inspect evidence as you go.** Use `ael scan --path <file> --anchors`. For non-indexed suites such as Tcl or Bats, read the test and give `impl.file` a `purpose` naming the assertion and what would break it. A file growing before a reply establishes ordering in that run. It cannot prove the data survived power loss.
8. **Review the draft.** Run `ael check --depth` after each risky path. For a setting without references, check whether it limits a guarantee or changes a failure outcome. For a shared test file, verify each claim independently. Leave meaningful settings and legitimate shared tests in place even if an advisory remains.

## Architectural taste

- **Hide changeable decisions (Parnas):** Cut components around secrets costly to leak (storage layout, wire format, auth policy, scheduler), not folder accidents.
- **Package discipline (Martin & Conway):** Eliminate unintentional cycles; depend in the direction of stability (`I = Ce/(Ca+Ce)`); code that changes together (`cochange`) or shares an owner (`CODEOWNERS`) usually belongs together.
- **Deep modules & seams (Ousterhout & Feathers):** Split operations when the caller obligation, failure outcome or recovery differs. A single entrypoint can cover a simple tool. A durability path can need separate append, sync and recovery contracts. Skip trivial wrappers.
- **Negative knowledge first (matklad):** `forbids`, `effects.forbids`, and `rejected_alternatives` prevent more mistakes than prose describing current behavior. Use layered, hexagonal, or functional-core/imperative-shell rules as templates for `forbids`.
- **Contract & deletion tests:** Keep an entity only if `ael contract <file>` answers a costly question for a stranger (owner, invariants + `ConfigGate`, failure semantics, forbidden imports, verifier) or changes a check result or evidenced rationale.

## Effect and trust-boundary lens

For inputs crossing trust boundaries, inspect `ael doc security.Bind security/taint`. If applicable, enable the security pack and identify the untrusted interface and the validation that protects the privileged operation.

External imports alone do not reveal all side effects—many are language syntax, globals, or syscalls. Check **both**:

| Category | Visible in `ael scan` raw external imports | Grep directly (`rg -n`) |
| --- | --- | --- |
| **Filesystem / durability** | `std::fs`, `node:fs`, `fs/promises`, `os`/`pathlib`, `<fcntl.h>` | `open(`, `fsync`, `fdatasync`, `mmap` |
| **Network / HTTP / RPC** | `tokio::net`, `hyper`, `reqwest`, `net/http`, `http`, `<sys/socket.h>` | `fetch(`, `WebSocket`, `XMLHttpRequest` |
| **Process / OS / env / clock** | `std::process`, `child_process`, `os/exec`, `subprocess`, `std::env` | `process.env`, `Date.now`, `SystemTime::now`, `execve` |
| **Persistence / DB / queues** | SQL drivers, KV/WAL crates, Redis/Kafka/S3 SDKs | — |
| **Security / crypto / auth** | TLS, JWT/HMAC, key-management, secret-store packages | `crypto.subtle` |
| **Memory / FFI boundary** | `libc`, `bindgen`, `napi`, `ctypes` | `unsafe`, `extern "C"`, `import "C"` |

## Triangulating subjective entities

Cross-check **intent streams** (docs, ADRs, CI workflows, manifests, commit messages) against **execution streams** (production code + tests) so stale docs do not enter `.ael/` and incidental code quirks do not overfit it:

| Intent | Execution | Action |
| --- | --- | --- |
| Present | In code + guarded by test | Emit as `Requirement` / `Constraint` / `Invariant` / `Measure` + `verified_by` |
| Present | In code, no test | Identify the gap in **Open questions**. Keep required guarantees visible. Use an `Assumption` only for an actual premise. |
| Present | Missing or contradicted in code | Do not encode it in `.ael/`. Ask the human if interactive; otherwise list it under **Open questions**. Use `status = "challenged"` only together with a `.ael/changes/<slug>.k` `Change` that is `motivated_by` it. |
| Absent | In code + regression test / `SAFETY:` guard | Promote only if it passes the filter below; otherwise list in **Open questions** |
| Absent | In code only | Drop as implementation detail (on R3/R4 paths only, flag as `Assumption` or list in **Open questions**) |

**Highest-signal sources and anti-overfitting filters:**
- **`Constraint`:** CI jobs, manifests (`no_std`, MSRV, edge runtime), lints, wire schemas. *Keep only if it would survive an internal rewrite.*
- **`Requirement`:** Public API/CLI, E2E tests, README promises. *Keep only if external callers depend on it.*
- **`Invariant`:** Regression/crash/fuzz tests, `SAFETY:`/`INVARIANT:` comments, `fix:` commits. *Keep only if a clean PR could pass the compiler and local unit tests while silently breaking it.* Leave genuinely system-wide or cross-cutting invariants unscoped (or scoped to the 2+ components they span) in `system.k`, and set a single-component `scope = [ref.component("<id>")]` on every subsystem-local invariant so `ael map` stays compact while `ael contract <file>` surfaces every local invariant.
- **`Measure` + `Bound`:** Benchmarks, CI budgets, explicit timeouts/quotas, SLAs. *Never invent numbers.*
- **`Decision`:** Reverted commits, long `fix:` messages, ADRs, `// Why not` comments. *Never hallucinate `rejected_alternatives`.*

**Human questions.** Do not pause unless the user asked for an interactive onboarding. Otherwise finish the spec and end with an **Open questions** section of at most 8 items: doc/code contradictions, accidental vs. intended edges, untested high-risk guards, and compatibility seams.

## Guardrails and stop rules

- Always bound `ael scan` with `--path` and/or `--limit`. Prefer `ael scan --path <file> --anchors` over hand-writing symbol paths.
- Batch `ael doc Component State Operation Flow Config Decision impl.Bind` before authoring `.ael/` to get types, defaults, and `check:` rules in one call; read `ael doc languages` for language-specific anchor rules.
- Read `ael contract <file>` on risky paths and inspect the underlying entities with `ael inspect <id>` for conditions and assumptions. Review new bindings before `ael lock`, then run `ael check --strict --depth`. Stop when another detail would change no check, contract or evidenced rationale.
