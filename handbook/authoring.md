# Authoring

A spec is good when it predicts what a diff will break. It is not a mirror of the code, and it has no target size. Every claim in it should be one that a plausible change could violate, so that the check or a reviewer can catch the change.

Hold each part of the spec to two tests.

- **The contract test.** Run `ael contract <file>` on a file where a mistake would be costly. Could an engineer who has not read the file say who owns it, what must stay true and under which configuration, what happens on failure, what it must not depend on, and which test guards it?
- **The deletion test.** Delete an entity that changes no check result, answers none of those questions, records no rejected alternative, and anchors no symbol.

This guide is about judgment. The facts are in the reference: `ael doc schema` for every kind, `ael doc <Kind>` for its fields and how to write them, `ael doc rules` for what is checked, and `ael doc languages` for how anchors are spelled in each language. Read the field's documentation before you fill it in.

## Procedure

- **Existing code (brownfield)** — Follow `ael doc onboarding` to establish ownership and import boundaries before deepening contracts by risk.
- **New project (greenfield, spec-first):** Run `ael init`, author `.ael/system.k` before writing code, verify with `ael check`, and add `impl.Bind` as code and tests land.
- **Review and lock:** Run `ael check --strict`, apply the contract test on each risky file with `ael contract <file>`, run `ael lock`, and re-verify before committing `.ael/`.

## Depth by risk

Do not size a spec by lines of code or by entity count. A storage engine of ten thousand lines needs deeper contracts than a CRUD service ten times its size. Size each component by what a wrong edit to it would cost.

| Risk | Examples | What to specify |
| --- | --- | --- |
| **R0** Vendored code, thin utilities | Stateless helpers | Ownership and one code anchor. |
| **R1** Pure leaf library | Data structures, codecs | R0, the rationale for hard choices, and the `forbids` that keep the leaf pure. |
| **R2** Stateful subsystem | Networking, cache, auth, scheduler | R1, the state it owns, and an operation for each distinct caller contract. |
| **R3** Concurrency, durability, distribution, security | WAL, replication, locking, task abort | R2, state phases and transitions, verified invariants with their config gates, forbidden effects, tradeoffs, assumptions, and crash-recovery flows. |
| **R4** Irreversible format, ABI or wire protocol | Disk formats, RPC, plugin ABI | R3, a named interface with its compatibility promise, corruption and abort flows, and decisions with rejected alternatives. |

## Conditions and failure

Trace a request from acceptance through scheduling, visibility, persistence and acknowledgment. At each step ask what the caller can observe if the process stops here.

- Put `when` on the narrowest guarantee that changes with configuration. Each `ConfigGate.any_of` matches exact strings. A range like `2-128` would match one literal value. Keep runtime exceptions such as recovery in the description beside the claim.
- Use `assumes` for external premises. A device honoring a completed sync is a premise. The writer waiting for that sync is an obligation. Record the consequence of a false premise in `if_broken`.
- Give each distinct caller response an entry in `errors`. A validation failure can leave storage unchanged. A sync failure can leave a complete append on disk. Explain how to check for that append before retrying.
- Separate claims that can fail independently. Link an operation to each invariant it protects with `preserves`. A conditional invariant repeated as an unconditional `post` would promise too much.

## Sizing entities

**Component.** Create one when a distinct owner, trust boundary or dependency rule changes how its code may change. A parent `Component` can be a pure logical container (no `owns` glob); its children own the files, inherit its `forbids`, and can set `visibility = "internal"` to stay private to that container. When unrelated concerns share a flat directory, give each its own top-level component with specific `owns` globs, and put vendored or generated files in `[ael] ignore`.

Never create a component whose only job is to own whatever is left, such as a `repo_root` that owns `src/**`. It silences the unowned-file error and hides every boundary beneath it. `ael vet` reports one.

A broad glob is right in one case: a subsystem that grows by adding siblings, such as `src/plugins/**`. Put the broad glob on that subsystem and narrower globs on its children. A new plugin directory is then owned on the day it appears, where a list of today's directories would leave it unowned.

**Operation.** Describe the place where a contract changes, not every function. That is an entry point callers use, a handoff of responsibility, a state transition, an effect, or a recovery step. Group implementations whose preconditions, effects, failures and ordering are the same. Split them when a difference would change a patch or a test.

**State.** Describe state when its ownership, lifecycle, derivation, sharing or consistency changes what a correct edit looks like. Otherwise it is an implementation detail.

**Fields.** An entity with only a title and a statement is thin. For a subsystem at R2 or above, go through `ael doc <Kind>` and fill every field that applies. Say whether a write is accepted, applied or durable.

**Negative knowledge.** Record what must not happen, and what was tried and rejected: `forbids` with a reason on each intended boundary, `rejected_alternatives` on each decision, and forbidden effects on hot or pure paths.

## Checked, locked or reviewed

- **Checked.** `ael doc rules` lists everything the engine compares with the code. A `check:` block in a schema, your own in `.ael/ext/` included, compares the spec with itself. It does not look at code.
- **Locked.** AEL knows that an anchored signature, a verifier or a labeled section exists and has not changed. It does not know that a test passes. When you report on a change, say whether the verifiers ran.
- **Reviewed.** Ordering, partial failure, retries, idempotency, and every `pre`, `post` and `statement` are prose. Confirm them against the source.

## Binding claims to code and tests

- Anchor each guard, state mutation or synchronization point that an entity names. There is no quota.
- In `verified_by`, bind the smallest existing test that would fail if the claim broke. Do not bind a whole test directory when one test or one `@ael-label` section does the work.
- Read the assertion before writing `purpose`. “Tests settlement” says little. “Submits unequal totals and asserts that the journal length stays unchanged” names a regression the test catches. Even a passing restart test can miss acknowledgment before sync. That needs a test that holds sync pending and checks that no confirmation escapes.
- Keep an uncovered obligation in the spec. Describe the missing evidence and leave it unbound. Split a partially covered claim when the test proves only one part.

## A worked slice

The slice below adds a `ledger` component to a spec that already declares `accounts` and `api` and owns their files. See the scratch project in `ael doc onboarding` for those declarations. The code defines `posting::Ledger` and `balance::read_balance`, and the tests define `settlement::rejects_unbalanced_entry`. Save this slice in `.ael/ledger/ledger.k`.

```kcl
import ael
import ael.impl
import ael.ref

ael.Interface("posting_api") {
    mechanism = "api"
    compatibility = "backward-compatible within v1"
    title = "Posting API"
    statement = "Accepts balanced double-entry posting batches and exposes read-only balance queries."
}

ael.Config(ref.component("ledger"), "sync_mode") {
    set_at = "boot"
    values = ["off", "full"]
    default = "full"
    title = "Sync mode"
    statement = "Controls whether journal appends fsync before acknowledging callers."
}

ael.Assumption("fsync_persists_to_media") {
    title = "fsync persists to media"
    statement = "The underlying filesystem honors fsync barriers before power loss."
    if_broken = "Acknowledged ledger entries can vanish after an unexpected reboot."
}

ael.Invariant("balanced_double_entry") {
    category = "safety"
    title = "Balanced double entry"
    statement = "Reject unequal debit and credit totals before appending to the journal."
    scope = [ref.component("ledger"), ref.component("accounts")]
}

ael.Invariant("durable_before_ack") {
    category = "consistency"
    title = "Durable before ack"
    statement = "Under sync_mode=full, journal entries are fsynced to disk before callers receive acknowledgment."
    scope = [ref.component("ledger")]
    when = [ael.ConfigGate { config = ref.component("ledger").config("sync_mode"), any_of = ["full"] }]
    assumes = [ref.assumption("fsync_persists_to_media")]
}

ael.Component("ledger") {
    runtime = "single_writer_service"
    title = "Ledger"
    statement = "Validates and appends immutable double-entry postings before updating account views."
    implements = [ref.interface("posting_api")]
    uses = [ael.Use(ref.component("accounts")) { purpose = "Applies committed postings to cached account balances." }]
    forbids = [ael.Forbid(ref.component("api")) { reason = "The offline importer must link the ledger without the HTTP server." }]
    preserves = [ref.invariant("balanced_double_entry"), ref.invariant("durable_before_ack")]
}

ael.State(ref.component("ledger"), "journal") {
    form = "log"
    persistence = "disk"
    access = "owner_only"
    concurrency = "append_only"
    phases = ["open", "flushing"]
    transitions = [
        ael.Transition {
            from = "open"
            to = "flushing"
            via = [ref.component("ledger").operation("post_entry")]
            condition = "batch debits equal credits"
        }
        ael.Transition {
            from = "flushing"
            to = "open"
            via = [ref.component("ledger").operation("post_entry")]
            condition = "append and optional fsync complete"
        }
    ]
    title = "Journal"
    statement = "Append-only durable log of committed double-entry postings."
    preserves = [ref.invariant("balanced_double_entry")]
}

ael.State(ref.component("accounts"), "balance_cache") {
    form = "cache"
    persistence = "memory"
    access = "owner_only"
    derived_from = ref.component("ledger").state("journal")
    consistency = "read-after-commit"
    invalidation = "Updated synchronously after journal append succeeds; rebuilt from journal on boot."
    title = "Balance cache"
    statement = "In-memory account balance projection derived from the durable ledger journal."
}

ael.Operation(ref.component("accounts"), "apply_posting") {
    title = "Apply posting"
    statement = "Applies a committed zero-sum ledger entry's leg deltas to the in-memory balance cache."
    writes = [ref.component("accounts").state("balance_cache")]
    pre = ["Entry has already been appended to ledger::journal."]
    post = ["Cached balances reflect every leg of the committed entry."]
    preserves = [ref.invariant("balanced_double_entry")]
}

ael.Operation(ref.component("ledger"), "post_entry") {
    interface = ref.interface("posting_api")
    title = "Post entry"
    statement = "Validates zero-sum balance, appends to the journal, then applies deltas to cached balances."
    calls = [ref.component("accounts").operation("apply_posting")]
    reads = [ref.component("ledger").state("journal")]
    writes = [ref.component("ledger").state("journal")]
    effects = ["io"]
    pre = ["Entry contains at least two legs whose signed amounts sum to zero."]
    post = [
        "Successful confirmation follows publication of the updated balances."
        "If validation fails before append, neither journal nor balance_cache is mutated."
    ]
    errors = {
        UnbalancedEntry = "Rejected before I/O when debit and credit sums differ; no state changes."
        JournalIoError = "Returned if append or fsync fails; if append succeeded before fsync failed, the caller cannot assume the write is absent and must look up the entry ID before retrying."
    }
    preserves = [ref.invariant("balanced_double_entry"), ref.invariant("durable_before_ack")]
}

ael.Operation(ref.component("accounts"), "read_balance") {
    interface = ref.interface("posting_api")
    title = "Read balance"
    statement = "Serves point-in-time account balances from memory without blocking or disk I/O."
    reads = [ref.component("accounts").state("balance_cache")]
    effects = { forbids = ["blocking", "io"] }
    post = ["Returns the latest committed balance snapshot without touching disk."]
}

ael.Decision("append_only_ledger") {
    title = "Append-only ledger"
    statement = "Post corrections as reversing entries rather than mutating historical ledger rows."
    rationale = "Immutable postings keep audit trails and balance replay deterministic."
    governs = [ref.component("ledger")]
    rejected_alternatives = { in_place_updates = "Overwriting historical rows breaks audit reconciliation." }
}

impl.Bind(ref.component("ledger")) {
    owns = [impl.glob("src/ledger/**")]
    code = [impl.symbol("posting::Ledger")]
}

impl.Bind(ref.component("accounts").operation("read_balance")) {
    code = [impl.symbol("balance::read_balance")]
}

impl.Bind(ref.invariant("balanced_double_entry")) {
    verified_by = [impl.symbol("settlement::rejects_unbalanced_entry", purpose = "Submits unequal totals and asserts that the journal length stays unchanged.")]
}
```

The balance update belongs in `Operation.calls`. Use `Use.parts` to identify a specific part relied on, such as a setting. Declare `via` only when the dependency goes through that interface. An indexed import line can support the component edge without proving any of those details. Compare `ael contract src/ledger/posting.rs` with `ael inspect operation.ledger::post_entry` to see which claims are bound to code.

## Repo-local extensions

The core kinds are general. Your stack's own vocabulary goes in `.ael/ext/*.k`: subclass a core kind, add typed fields, and constrain them in a `check:` block that fails at compile time. Typical additions are an execution context, a durability stage, the arity of a command, or a minimum reader version for a format.

A top-level kind takes `[slug: str]` and sets `id = slug`. A kind owned by a component (`State`, `Operation`, `Config`) takes `[comp: ael.ComponentRef, slug: str]` and sets both `id` and `component`. Save this schema in `.ael/ext/endpoint.k`.

```kcl
import ael

schema Endpoint[comp: ael.ComponentRef, slug: str](ael.Operation):
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    component: ael.ComponentRef = comp
    subtype = "endpoint"
    idempotent: bool = False
    idempotency_header?: str
    check:
        (idempotency_header and len(idempotency_header) > 0) if idempotent, "idempotent endpoints must declare idempotency_header"
```

In a `check:` block, `expr if cond` tests `expr` only when `cond` holds. Do not add `else`.

Use the new kind in `.ael/api/endpoints.k` alongside the existing `component.api` declaration.

```kcl
import ael.ref
import ext

ext.Endpoint(ref.component("api"), "put") {
    title = "Put"
    statement = "Accepts a client write and identifies retries by their key."
    idempotent = True
    idempotency_header = "Idempotency-Key"
}
```

Remove `idempotency_header` and run `ael check`. The schema should reject the endpoint. Restore the header and check again. This rule protects declarations of `ext.Endpoint` only. Inspect the handler and its tests to confirm that repeated keys actually suppress duplicate writes. Bind the operation to the handler so `ael contract` shows the extension fields.

## Several authors

One person owns `[ael] ignore`, `.ael/system.k` and the final review. Each other author writes one subsystem directory. A subsystem file cannot import another subsystem's files, so the directories do not conflict. Any author can run `ael check` at any time.

## When to stop

Stop when all of these hold.

1. `ael check --strict` passes, and you have addressed actionable advisories from `ael vet`.
2. The contracts for risky edits pass the contract test.
3. Every subsystem at R2 or above has the fields that apply to it.
4. One more entity would change no check result, no contract and no recorded reason.
