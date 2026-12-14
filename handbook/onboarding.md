# Brownfield onboarding

Start with a change that would be expensive to get wrong. For a ledger, could an HTTP refactor pull a server dependency into the offline importer? Could a caller see success before the journal reaches disk? The first question points to an import boundary. The second needs an ordering guarantee, its conditions and a test.

## Converge on ownership with `ael vet`

1. Sketch the intended boundaries from entry points, build manifests, deployment units, design decisions and owners. Identify what can change behind each interface.
2. Run `ael scan --path src --limit 20`. Compare imports and file groups with the sketch. Use `--group-by file` for flat trees. Follow the printed continuation commands for truncated sections.
3. Run `ael init` if needed. Draft components and `owns` globs in `.ael/system.k`. Exclude generated and vendored files deliberately in `[ael] ignore`. A logical parent can group children and pass down import boundaries without owning files itself.
4. Run `ael vet` after each revision. Resolve unowned prefixes and overlapping owners first. Then examine divergences, absences and failing prohibitions. Trace a sample import to its use before adding a dependency. An absence can mean a stale declaration, an indirect include or a runtime dependency outside the index.
5. Use `ael vet --section cochange` and `ael vet --section cohesion` to investigate cycles and files that move together. Redraw a misplaced boundary and check the same samples again. Stop when you can explain the remaining differences. Record accidental dependencies as debt. Adding `uses` just to empty the report would bless them.
6. Justify each `forbids` with a concrete reason or a shared rule in `per`. A one-way edge alone says nothing about whether the reverse direction would be harmful. Run `ael check` to exercise the prohibition.

## Follow the costly changes

Use the R0–R4 table in `ael doc authoring` to choose how deeply to model each boundary. For a wire protocol, for example, check what happens when old readers encounter new writes.

For each risky file run `ael scan --path <file> --anchors`. Bind the smallest stable entry point and the specific test assertion that would catch the regression. Inspect non-indexed suites directly. Compare `ael contract <file>` and `ael contract --full <file>` with the source. Look for an omitted configuration, a lost error outcome or an assumption that would turn conditional success into an unconditional promise.

## Effect and trust-boundary lens

External imports alone do not reveal all side effects—many are language syntax, globals, or syscalls. Check **both**:

| Category | Visible in `ael scan` raw external imports | Grep directly (`rg -n`) |
| --- | --- | --- |
| **Filesystem / durability** | `std::fs`, `node:fs`, `fs/promises`, `os`/`pathlib`, `<fcntl.h>` | `open(`, `fsync`, `fdatasync`, `mmap` |
| **Network / HTTP / RPC** | `tokio::net`, `hyper`, `reqwest`, `net/http`, `http`, `<sys/socket.h>` | `fetch(`, `WebSocket`, `XMLHttpRequest` |
| **Process / OS / env / clock** | `std::process`, `child_process`, `os/exec`, `subprocess`, `std::env` | `process.env`, `Date.now`, `SystemTime::now`, `execve` |
| **Persistence / DB / queues** | SQL drivers, KV/WAL crates, Redis/Kafka/S3 SDKs | — |
| **Security / crypto / auth** | TLS, JWT/HMAC, key-management, secret-store packages | `crypto.subtle` |
| **Memory / FFI boundary** | `libc`, `bindgen`, `napi`, `ctypes` | `unsafe`, `extern "C"`, `import "C"` |

## Compare intent with code and tests

Check docs, decisions, CI workflows, manifests and commit messages against production code and tests.

| Intent | Execution | Action |
| --- | --- | --- |
| Present | In code + guarded by test | Emit as `Requirement` / `Constraint` / `Invariant` / `Measure` + `verified_by` |
| Present | In code, no test | Preserve the evidenced obligation and flag the missing test |
| Present | Missing or contradicted in code | Do not encode it in `.ael/`. Ask the human if interactive; otherwise list it under **Open questions**. Use `status = "challenged"` only together with a `.ael/changes/<slug>.k` `Change` that is `motivated_by` it. |
| Absent | In code + regression test / `SAFETY:` guard | Promote only if it passes the filter below; otherwise list in **Open questions** |
| Absent | In code only | Drop as implementation detail (on R3/R4 paths only, list in **Open questions**) |

### Which claims to keep

- **`Constraint`:** CI jobs, manifests (`no_std`, MSRV, edge runtime), lints, wire schemas. *Keep only if it would survive an internal rewrite.*
- **`Requirement`:** Public API/CLI, E2E tests, README promises. *Keep only if external callers depend on it.*
- **`Invariant`:** Regression/crash/fuzz tests, `SAFETY:`/`INVARIANT:` comments, `fix:` commits. *Keep only if a clean PR could pass the compiler and local unit tests while silently breaking it.* Leave genuinely system-wide or cross-cutting invariants unscoped (or scoped to the 2+ components they span) in `system.k`, and set a single-component `scope = [ref.component("<id>")]` on every subsystem-local invariant so `ael map` stays compact while `ael contract <file>` surfaces every local invariant.
- **`Measure` + `Bound`:** Benchmarks, CI budgets, explicit timeouts/quotas, SLAs. *Never invent numbers.*
- **`Decision`:** Reverted commits, long `fix:` messages, ADRs, `// Why not` comments. *Never hallucinate `rejected_alternatives`.*

**Human questions.** Do not pause unless the user asked for an interactive onboarding. Otherwise finish the spec and end with an **Open questions** section of at most 8 items: doc/code contradictions, accidental vs. intended edges, untested high-risk guards, and compatibility seams.

## Try the ledger example

In a scratch project with the Rust files named in `ael doc authoring`, run `ael init`. Put the two existing owners in `.ael/system.k`.

```kcl
import ael
import ael.impl
import ael.ref

ael.Component("accounts") { title = "Accounts", statement = "Serve committed balances." }
ael.Component("api") { title = "HTTP server", statement = "Accept posting requests." }
impl.Bind(ref.component("accounts")) { owns = [impl.glob("src/accounts/**")] }
impl.Bind(ref.component("api")) { owns = [impl.glob("src/api/**")] }
```

Add the three files from `ael doc authoring`. Trace the write through the ledger and compare its declared call with the imports the index found.

```sh
ael vet --component ledger
ael map
ael contract --full src/ledger/posting.rs
ael inspect operation.ledger::post_entry
```

If decoders and writers share a component, ownership alone cannot keep decoders out of the journal. A repo-local subclass in `.ael/ext/*.k` can require an executor and reject direct journal access in a decoder's declared `reads` or `writes`. Allow a decoder to call the writer. Test both cases and trace the actual accesses in code. The endpoint example in `ael doc authoring` shows how to write and test such a `check:` block.

## Review and lock

Read the modeling advisories from `ael vet` beside each claim. Check whether a file-level verifier would still pass if the claim broke. Run the tests separately. Review the bindings, run `ael lock`, inspect the lock diff and run `ael check --strict`. When an existing spec changes, obtain human acceptance for `--allow-spec-edit` as described in `ael doc workflow`.
