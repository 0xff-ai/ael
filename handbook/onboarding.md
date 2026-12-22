# Brownfield onboarding

Start with a change that would be expensive to get wrong. Could an HTTP refactor pull the server into an offline importer? Could a caller see success before the journal reaches disk? The first question points to an import boundary. The second needs an ordering guarantee, its conditions and a test.

## Find the evidence

Read the README, changelog and public API examples for promises callers rely on. Trace one promise through the implementation and read the test assertions. A restart test that checks only the final balance tells you little about when a caller first saw success.

Look for reasoning in architecture decision records (ADRs), pull request discussions and commit history. A revert can explain why the team rejected an alternative. Record `rejected_alternatives` only when you can establish what ruled an option out. If the code contradicts a documented promise, flag the discrepancy for review.

| Claim | Evidence to look for |
| --- | --- |
| `Requirement` | An outcome that a caller relies on across implementations. |
| `Constraint` | A platform, policy or compatibility limit in CI, manifests or wire schemas. |
| `Invariant` | A property a regression test, crash test or safety comment protects. |
| `Measure` and `Bound` | A measured quantity and an explicit budget, quota or threshold with units. |
| `Decision` | A choice still in force and the reason it shapes today's boundaries. |

Set `scope = [ref.component("<id>")]` on subsystem-local invariants so `ael map` stays focused and `ael contract <file>` shows the local guarantees. Put cross-component invariants in `.ael/system.k` and list the components they span in `scope`.

## Review a draft with `ael challenge`

Run `ael challenge` for all findings or combine `--symbols`, `--boundaries` and `--evidence`. The command highlights public methods on modeled receivers, related free functions, ownership and dependency discrepancies, and evidence that may need closer inspection. Findings are advisory. Read the source and test assertions to decide which matter.

Use `--component <ID>` to focus on a component. With `--changed`, the command compares the working tree with `HEAD` or `--base <REV>`. It includes symbols in changed files or related to touched operations, edges touching affected components, ownership on affected files and evidence for touched claims. Each kind has its own page of results. Follow its continuation command to read more.

1. Sketch boundaries from entry points, build manifests, deployment units and owners. Identify what can change behind each interface.
2. Run `ael scan --path src --limit 20`. Compare imports and file groups with your sketch. Follow the continuation commands for truncated sections.
3. Run `ael init` if needed. Draft components and `code` globs in `.ael/system.k`. Use `[ael] ignore` to exempt generated, vendored and test files from production ownership. Ignored tests stay indexed for symbol verifiers.
4. Run `ael challenge --boundaries` after each revision. Resolve unowned files and overlapping owners first. Trace a sample import to its use before declaring a dependency. A declared edge missing from the index could be stale, indirect or resolved at runtime.
5. Use `ael scan --section cochange` to see which files often change together. Confirm the reason in the source before moving a boundary.
6. Explain each intended prohibition with a `reason` or a governing rule in `Forbid.per`. A one-way dependency alone tells you little about the cost of the reverse edge, while leaf foundation components (allocators, containers, codecs) often warrant upward `forbids` so umbrella headers or flat packages never pull runtime state into reusable primitives. Run `ael check` to exercise the rule.

For a flat package, run `ael scan --group-by file` and partition ownership by responsibility. In a Go package at the repository root, consensus might own `[impl.glob("raft_*.go"), impl.glob("log.go")]` and transport might own `[impl.glob("rpc_*.go")]`. Give each new file a deliberate owner. Write globs relative to the repository root with `/` separators even on Windows, for example `src/raft_*.go`.

## Build references

Use `ref.<kind>("id")` for top-level entities. Chain operations, state and configuration from the owning component.

    import ael.ref
    ref.component("c").operation("op")
    ref.component("c").state("journal")
    ref.component("c").config("sync_mode")
    ref.requirement("offline_posting")
    ref.decision("transport_independence")

## Record dependency debt

- **Active migration.** Declare the intended `Forbid`. In `.ael/changes/<slug>.k`, use `Change.waivers` to cover the existing violation. Name the rule, the narrowest responsible scope and the work that removes the waiver. See `ael doc workflow`.
- **Tolerated coupling.** Describe the actual dependency with `Use` and document the tradeoff. If evidence calls a premise into question, mark the `Assumption` with `status = "challenged"` and reference it in an active `Change.motivated_by`. A challenged assumption grants no waiver.

## Follow the costly changes

Use the R0 to R4 table in `ael doc authoring` to choose depth. Follow each risky path through configuration, side effects and failure. Check imports alongside the source. Globals, system calls and language features can hide effects from the import graph.

| Category | Visible in `ael scan` raw external imports | Grep directly (`rg -n`) |
| --- | --- | --- |
| **Filesystem / durability** | `std::fs`, `node:fs`, `fs/promises`, `os`/`pathlib`, `<fcntl.h>` | `open(`, `fsync`, `fdatasync`, `mmap` |
| **Network / HTTP / RPC** | `tokio::net`, `hyper`, `reqwest`, `net/http`, `http`, `<sys/socket.h>` | `fetch(`, `WebSocket`, `XMLHttpRequest` |
| **Process / OS / env / clock** | `std::process`, `child_process`, `os/exec`, `subprocess`, `std::env` | `process.env`, `Date.now`, `SystemTime::now`, `execve` |
| **Persistence / DB / queues** | SQL drivers, KV/WAL crates, Redis/Kafka/S3 SDKs | Transaction commits, queue acknowledgments |
| **Security / crypto / auth** | TLS, JWT/HMAC, key-management, secret-store packages | `crypto.subtle` |
| **Memory / FFI boundary** | `libc`, `bindgen`, `napi`, `ctypes` | `unsafe`, `extern "C"`, `import "C"` |

Run `ael scan --path <file> --anchors`. Bind the smallest stable entry point and the test that catches the regression. For missing coverage, record what could escape in `impl.Gap`. Compare `ael contract <file>` and `ael contract --full <file>` with the source. Check whether each promise still holds during recovery or under another configuration.

## Try the ledger example

In a scratch project, run `ael init`. The example expects `src/ledger/posting.rs`, `src/accounts/balance.rs`, `src/api/http.rs` and `tests/settlement.rs` with the symbols in `ael doc authoring`.

Put the two existing owners in `.ael/system.k`.

```kcl
import ael
import ael.impl
import ael.ref

ael.Component("accounts") { title = "Accounts", statement = "The accounts component maintains balances for every committed ledger entry." }
ael.Component("api") { title = "HTTP server", statement = "The HTTP server accepts posting requests from external ledger clients." }
impl.Bind(ref.component("accounts")) { code = [impl.glob("src/accounts/**")] }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**")] }
```

Add the three files from `ael doc authoring`. Trace the write through the ledger and compare its declared call with the imports the index found.

```sh
ael challenge --component ledger
ael map
ael contract --full src/ledger/posting.rs
ael inspect operation.ledger::post_entry
```

## Review and pin

Review the `ael challenge` findings and run the tests separately. For a new spec, review the bindings, run `ael pin`, inspect the pin file diff and run `ael check --strict`. For changes to a committed spec, follow the human review process in `ael doc workflow`.
