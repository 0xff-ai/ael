# Authoring

A spec is good when it predicts what a diff will break. It is not a mirror of the code, and it has no target size. Every claim in it should be one that a plausible change could violate, so that the check or a reviewer can catch the change.

Hold each part of the spec to two tests.

- **The contract test.** Run `ael contract <file>` on a file where a mistake would be costly. Could an engineer who has not read the file say who owns it, what must stay true and under which configuration, what happens on failure, what it must not depend on, and which test guards it?
- **The deletion test.** Delete an entity that changes no check result, answers none of those questions, records no rejected alternative, and anchors no symbol.

This guide is about judgment. The facts are in the reference: `ael doc schema` for every kind, `ael doc <Kind>` for its fields and how to write them, `ael doc rules` for what is checked, and `ael doc languages` for how anchors are spelled in each language. Read the field's documentation before you fill it in.

## Procedure

- **Existing code (brownfield):** Follow `ael doc onboarding` for the full meet-in-the-middle reflexion loop (`ael scan` → `ael init` → ownership-only draft → `ael reconcile` → intent-backed `forbids` → deepen by risk R0–R4 → review with `ael check --depth`).
- **New project (greenfield, spec-first):** Run `ael init`, author `.ael/system.k` before writing code, verify with `ael check`, and add `impl.Bind` as code and tests land.
- **Review and lock:** Run `ael check --depth` while drafting. Review `ael contract <file>` and inspect the conditions on each guarantee with `ael inspect <id>`. Review new bindings, run `ael lock`, then `ael check --strict --depth`.

## Depth by risk

Do not size a spec by lines of code or by entity count. A storage engine of ten thousand lines needs deeper contracts than a CRUD service ten times its size. Size each component by what a wrong edit to it would cost.

| Risk | Examples | What to model |
| --- | --- | --- |
| **R0** Vendored code, thin utilities | Stateless helpers | Ownership and one code anchor. |
| **R1** Pure leaf library | Data structures, codecs | R0, the rationale for hard choices, and the `forbids` that keep the leaf pure. |
| **R2** Stateful subsystem | Networking, cache, auth, scheduler | R1, the state it owns, and an operation for each distinct caller contract. |
| **R3** Concurrency, durability, distribution, security | WAL, replication, locking, task abort | R2, state phases and transitions, verified invariants with their config gates, forbidden effects, tradeoffs, assumptions, and crash-recovery flows. |
| **R4** Irreversible format, ABI or wire protocol | Disk formats, RPC, plugin ABI | R3, a named interface with its compatibility promise, corruption and abort flows, and decisions with rejected alternatives. |

## Sizing entities

**Component.** Create one when a distinct owner, trust boundary or dependency rule changes how its code may change. A parent `Component` can be a pure logical container (no `owns` glob); its children own the files, inherit its `forbids`, and can set `visibility = "internal"` to stay private to that container. When unrelated concerns share a flat directory, give each its own top-level component with specific `owns` globs, and put vendored or generated files in `[ael] ignore`.

Never create a component whose only job is to own whatever is left, such as a `repo_root` that owns `src/**`. It silences the unowned-file error and hides every boundary beneath it. `ael check --depth` reports one.

A broad glob is right in one case: a subsystem that grows by adding siblings, such as `src/plugins/**`. Put the broad glob on that subsystem and narrower globs on its children. A new plugin directory is then owned on the day it appears, where a list of today's directories would leave it unowned.

**Operation.** Model the place where a contract changes, not every function. That is an entry point callers use, a handoff of responsibility, a state transition, an effect, or a recovery step. Group implementations whose preconditions, effects, failures and ordering are the same. Split them when a difference would change a patch or a test.

**State.** Model state when its ownership, lifecycle, derivation, sharing or consistency changes what a correct edit looks like. Otherwise it is an implementation detail.

**Fields.** Record each fact once, in a field that a tool can use. Add prose only when omitting it could mislead a caller or future editor. Keep helper names in anchors. Distinguish acceptance, application and durability of writes. Use `pre` for caller obligations, `post` for additional guarantees on success, `errors` for failure outcomes and `when` for configuration gates. Check each `post` against every normal return. A skipped step can be a successful outcome. Qualify the guarantee where it appears, even if a separate invariant already has a gate.

**Negative knowledge.** Record what must not happen, and what was tried and rejected: `forbids` with a reason on each intended boundary, `rejected_alternatives` on each decision, and forbidden effects on hot or pure paths.

## Checked, locked or reviewed

Know which of the three each claim gets.

- **Checked.** `ael doc rules` lists everything the engine compares with the code. A `check:` block in a schema, your own in `.ael/ext/` included, compares the spec with itself. It does not look at code.
- **Locked.** AEL knows that an anchored signature, a verifier or a labeled section exists and has not changed. It does not know that a test passes. When you report on a change, say whether the verifiers ran.
- **Reviewed.** Ordering, partial failure, retries, idempotency, and every `pre`, `post` and `statement` are prose. Confirm them against the source.

Three rules follow for binding.

- Anchor each guard, state mutation or synchronization point that an entity names. There is no quota.
- Read the assertion before adding `verified_by`. Bind the smallest test that would fail if this claim broke. For a whole-file reference, name that test and its assertion in `purpose`.
- Could the test pass while the guarantee fails? If so, omit that binding and report the gap. Bind a weaker claim only if it matters independently. Reserve `Assumption` for premises the system relies on.

## A worked slice

The slice below adds a `ledger` component to a spec that already declares `accounts` and `api` and owns their files. The code defines `posting::Ledger` and `balance::read_balance`, and the tests define `settlement::rejects_unbalanced_entry`.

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
    statement = "Every posted ledger entry sums debits and credits to zero before account balances update."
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
    forbids = [ael.Forbid(ref.component("api")) { reason = "Ledger core never calls up into HTTP handlers." }]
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
    statement = "In-memory account balance projection derived from the ledger journal."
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
    pre = ["Entry contains at least two legs."]
    errors = {
        UnbalancedEntry = "Rejected before I/O when debit and credit sums differ; no state changes."
        JournalIoError = "Returned if append or fsync fails; if append succeeded before fsync failed, the caller cannot assume the write is absent and must inspect or reconcile by entry ID."
    }
    preserves = [ref.invariant("balanced_double_entry"), ref.invariant("durable_before_ack")]
}

ael.Operation(ref.component("accounts"), "read_balance") {
    interface = ref.interface("posting_api")
    title = "Read balance"
    statement = "Returns the latest committed balance snapshot."
    reads = [ref.component("accounts").state("balance_cache")]
    effects = { forbids = ["blocking", "io"] }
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
    verified_by = [impl.symbol("settlement::rejects_unbalanced_entry")]
}
```

The read needs no extra `post`. Its statement gives the result and its effects already forbid blocking and disk I/O. The write distinguishes rejection before append from an uncertain outcome after a sync failure.

**Try to disprove the guarantee before locking.** Could a caller receive an acknowledgment without a sync? With `sync_mode=off`, yes. Keep `post_entry` available in both modes and gate only `durable_before_ack` on `full`. The filesystem honoring the barrier is a separate assumption. The unbalanced-entry test proves nothing about sync. Look for a test of acknowledgment ordering and report the gap if none exists.

## Repo-local extensions

Extend a core kind in `.ael/ext/*.k` with typed fields and compile-time checks. Before adding a field, name an invalid declaration the core schema accepts and show how your `check:` rejects it. A background worker declaring a write to main-thread-only state is a useful counterexample. Requiring a recovery paragraph checks only that someone wrote text. Reuse core fields and point to generated metadata at its source.

A top-level kind takes `[slug: str]` and sets `id = slug`. A kind owned by a component (`State`, `Operation`, `Config`) takes `[comp: ael.ComponentRef, slug: str]` and sets both `id` and `component`:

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

Use the new kind in a spec that declares `component.api`:

```kcl
import ael.ref
import ext

ext.Endpoint(ref.component("api"), "put") {
    title = "Put"
    statement = "Accepts a client write and returns once its batch is durable."
    idempotent = True
    idempotency_header = "Idempotency-Key"
}
```

`ael contract` prints an extension's fields with the rest of the entity.

## Several authors

One person owns `[ael] ignore`, `.ael/system.k` and the final review. Each other author writes one subsystem directory. A subsystem file cannot import another subsystem's files, so the directories do not conflict. Any author can run `ael check` at any time.

## When to stop

Stop when all of these hold.

1. `ael check --strict --depth` passes, and no advisory is left that you would act on.
2. The contracts for risky edits pass the contract test.
3. Each risky guarantee has been checked against failure paths, configuration exceptions and the actual evidence.
4. One more entity would change no check result, no contract and no recorded reason.
