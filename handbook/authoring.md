# Authoring

Help a reader answer four questions. What outcome do callers depend on (intent)? Which boundaries protect it (architecture)? How does a request succeed or fail (behavior)? Why did the team choose this design (reasoning)?

**The four facets set breadth. Risk sets depth.**

At every tier, write a `Requirement` for each outcome callers rely on. Link the component, operation or flow that delivers it with `satisfies`. Record a consequential choice as a `Decision`. Name what it `affects` and use `rejected_alternatives` for options the team considered and the cost that ruled each one out.

- **The contract test.** Run `ael contract <file>` where a mistake would be costly. Can a newcomer identify the owner, forbidden dependencies, guarantees and their conditions, failure behavior and the test that guards each claim?
- **The deletion test.** Delete an entity that changes no check result, answers none of the reader's questions, states no purpose or reason a reader needs, and anchors no symbol.

## Context (`ael.System` and `ael.Term`)

Before modeling components or code, you can frame the workspace with optional, anonymous Context declarations. Context precedes the four facets, appears at the top of `ael map` and the Workbench, and carries no slugs, references, bindings, or pins.

- Declare at most one `ael.System` per workspace to name the system (its `title` replaces inferred root component names in `ael map`) and summarize its purpose, central design, and scope.
- Declare repeatable `ael.Term` blocks for canonical domain concepts. Each `title` is unique across the workspace (case- and whitespace-folded). Use optional `avoid` for confused synonyms of that specific concept, not as a global word ban.

Save workspace framing in `.ael/context.k` (or alongside cross-subsystem claims in `.ael/system.k`):

```kcl
import ael

ael.System {
    title = "Ledger"
    statement = "Double-entry accounting service and offline posting library."
    description = """
    Validates zero-sum postings, appends them to an immutable journal, and serves
    read-after-commit account balances independently of transport layers.
    """
}

ael.Term {
    title = "Posting"
    statement = "An immutable balanced set of debit and credit legs appended to the journal."
    avoid = ["transaction", "record"]
}
```

## Depth by risk

Choose the depth of each component by the cost of a wrong edit. A small storage engine can warrant deeper contracts than a much larger web service.

| Risk | Examples | What to specify |
| --- | --- | --- |
| **R0** Thin utility | Stateless helpers | Ownership and a stable entry point. |
| **R1** Pure library | Data structures, codecs | Dependencies and effects that would break purity. |
| **R2** Stateful subsystem | Cache, scheduler | State ownership and an operation for each distinct caller contract. |
| **R3** Concurrency, durability or security | Replication, locks, authentication | Transitions, conditional invariants, assumptions, forbidden effects and recovery paths. |
| **R4** Lasting compatibility commitment | Disk format, wire protocol, plugin ABI | A named interface, compatibility rules and behavior on corruption or abort. |

## Requirement, invariant or external fact

Ask these questions of each claim, in order. The first yes decides.

| Question | Where it goes | Example |
| --- | --- | --- |
| Is it a fact about a system we do not own, true whatever our code does? | The `statement` of the `Extern` that declares the system | "The bank feed can deliver a settlement file twice." |
| Could a single state or step of the running system break it? | `Invariant` | "Debits equal credits in every posting." One unbalanced write breaks it. |
| Is it an outcome or condition that users, a platform or a policy demand? | `Requirement` | "The importer builds for Windows, which branch offices run." |

Neither who imposes a claim nor how long it must hold decides its kind. An auditor may demand balanced postings for ten years, but one write can still break them, so they are an `Invariant`. A claim that gets no yes may be a `Decision`.

The kind decides what AEL checks. An `Invariant` needs a `scope` and an entity in that scope that `preserves` it, and in the `safety` or `security` category it also needs a verifier or an `impl.Gap`. A `Requirement` needs a component, operation or flow that `satisfies` it, which is also how it reaches `ael contract <file>`. It has no `scope`. Say in the `statement` who imposes it, because nothing else marks it as non-negotiable.

An external fact often has a consequence for your code. Record that separately: "Loading the same settlement file twice posts it once" is an `Invariant`.

## Choose entities and fields

Give a `Component` a distinct responsibility or dependency boundary. A logical parent can leave ownership to its children. They inherit its `forbids`. A broad glob like `src/plugins/**` suits a subsystem that grows by adding siblings. A catch-all owner for leftover files hides missing boundaries.

A `parent` does not restrict who may use its children. A component may use any other until an entry in its own or an inherited `forbids` rules it out, and `ael check` tests that entry against source imports as well as the spec. To reserve a component for some callers, forbid it in the others: `forbids = [ref.Extern("etcd", reason = "Only the API server talks to etcd.")]`. Put the entry on a parent that the excluded components share, so that children added later inherit it. A new component outside that parent can use the reserved one until someone adds the entry there too.

Declare an `Extern` for a dependency outside this repository that the spec needs to name: a database a component uses, a kernel an invariant relies on, a library only one component may import. Do not declare one for every third-party package. Refer to `ael.Extern("etcd")` with `ref.Extern("etcd")`, and bind its packages with `impl.Package`.

Group operations that share preconditions, effects, failure behavior and ordering. Split them when a difference changes a caller's response or the test you would write. Describe `State` when its ownership, its lifecycle or what its readers can count on affects a correct edit. Both name the component they belong to in `owner`, which decides what they may call and access, whose waivers and `Change` scopes cover them, and which files their symbols are looked up in first. To move one to another component, change `owner`. Its ID stays the same, and `ael diff` lists the move as breaking.

Use optional fields where they change a check or explain a consequence. Omit parameter types the signature already gives you.

- List in `uses` every component this one calls or imports, and every interface it depends on. Give the reason when the target's name does not: `ref.Extern("etcd", purpose = "Stores cluster objects.")` or `ref.Interface("cni", purpose = "Configures pod networking.")`. `purpose` is valid only in `uses`. An interface there does not permit a call or an import into the component that implements it, so list that component too when the code reaches it directly.
- Explain a prohibition on its reference. Use `per` when the boundary follows from a recorded requirement, invariant or decision: `ref.Component("api", per = ref.Decision("log_first"))`. Use `reason` for a local explanation that no entity records: `ref.Component("ui", reason = "The store must work without the HTTP layer.")`. Both arguments are valid only in `forbids`. Check whether pure foundation or primitive components intentionally forbid upward imports into application or runtime layers, especially where an umbrella header or flat package could otherwise pull higher layers in silently.
- Read `forbids` as a rule about the running program. An import that is certain to be erased never counts, for files in the repository and for external packages alike: `import type`, `export type` and `import("x").T` in TypeScript, and an import under `if TYPE_CHECKING:` in Python. An inline `import { type T }` counts, because the compiler can keep it as `import {}` and still load the module. Write `import type { T }` if only the type is needed. A spec cannot forbid a type-only import. When a type dependency across a boundary matters, move the shared types to a component of their own that both sides use.
- Declare `effects = { forbids = ["blocking", "io"] }` alongside positive `effects` when an event-loop, async or real-time hot-path operation must stay free of synchronous I/O or blocking calls.
- Trace a `Flow` when ordering across operations matters. Point `Step.on_error` to the operation or flow that handles failure.

## What a state guarantees

A `State` says what a reader can count on after something happens to the data. Its `guarantees` block has one field for each kind of event.

| When | Field | Question |
| --- | --- | --- |
| Something fails | `durability` | What survives? |
| Someone else accesses the data at the same time | `isolation` | What can a reader see? |
| The data is a copy and its source changes | `freshness` | How far behind can it be? |

Answer each question in a sentence or two. `durability` and `isolation` are always required. `freshness` is required with `derived_from` and is an error without it. "None. Lost when the process exits." is a complete answer, because it tells the reader not to rely on more.

| Field | Good | Bad | What the bad answer leaves out |
| --- | --- | --- | --- |
| `durability` | "Acknowledged writes survive a process crash. Power loss can lose the last second of them." | "Synced to disk." | Which writes survive, and which failures. |
| `isolation` | "A reader sees the balances from before or after a posting, never a mix." | "Protected by a mutex." | What the reader can see. |
| `freshness` | "Up to five seconds behind the orders table." | "Invalidated by change events." | How old a value can be. |

- Answer for the reader, not for the author of the code. If someone replaced the lock, the file format or the refresh job and kept the behavior, every answer should still be true. Put a mechanism worth recording in `description`.
- The reader is any code that `access` lets in, including the component itself. Mention a reader outside the system, such as a backup tool, only when the system supports one.
- Name the failures that differ. A process crash, power loss and a lost disk often have different answers.
- Leave out what another field says. Who may read or write is `access`. That a writer waits, or how long, goes in `description`, because `isolation` is about what is visible. Whether a write applies completely or not at all belongs to the `Operation`, in `post` and `errors`.
- Write ordering ("delivered in the order they arrive") and retention ("deleted after two weeks") as an `Invariant` and list it in the state's `preserves`. They hold all the time rather than after one kind of event, so none of the three questions asks for them. If no reader relies on one, or the `statement` already says it, add nothing.

Give a guarantee its own `Invariant` as well when any of these is true:

- It has a test. Only the invariant can bind it as a verifier.
- Code outside the component relies on it.
- It holds only under some settings, which go in `holds_in`.

The state then lists the invariant in `preserves`, and the answer stays short. It names the invariant instead of repeating its conditions. In the [worked slice](#a-worked-slice), the journal survives a crash under every setting and power loss only under some, so its answer is "Acknowledged postings survive a process crash. `durable_before_ack` covers power loss."

## Phases

When a `State` goes through a lifecycle, declare its phases in order and the transitions between them. A transition names its two phases with `ref.Phase`, which always means a phase of the same `State`.

    phases = [ael.Phase("open"), ael.Phase("sealed") {statement = "Accepts no more entries."}]
    transitions = [
        ael.Transition {from = ref.Phase("open"), to = ref.Phase("sealed"), via = [ref.Operation("append")]}
    ]

- Give a phase a `statement` when its name does not tell a reader what is allowed or guaranteed in it. `sealed` leaves open whether reads still work or writes fail, so it needs one. `open` beside it does not.
- Say what holds during the phase. What triggers a move to the next one goes in the transition's `via` and `condition`.
- A phase is not an entity. It has no ID, so nothing outside the `State` can refer to it. When other code relies on what a phase guarantees, write an `Invariant` and list it in the state's `preserves`.

## Conditions and failure

Trace a request from acceptance through scheduling, visibility, persistence and acknowledgment. At each step ask what the caller can observe if the process stops here.

- Use `holds_in` when a setting decides whether a guarantee holds. See [Regimes](#regimes). Keep runtime exceptions such as recovery in the description beside the claim.
- Use `assumes` for external premises. A device honoring a completed sync is a premise. The writer waiting for that sync is an obligation. Record the consequence of a false premise in `if_broken`.
- Give each distinct caller response an entry in `errors`. A validation failure can leave storage unchanged. A sync failure can leave a complete append on disk. Explain how to check for that append before retrying.
- Separate claims that can fail independently. Link an operation to each invariant it protects with `preserves`. A conditional invariant repeated as an unconditional `post` would promise too much.

## Regimes

A regime is a set of conditions under which a guarantee holds. Declare your repository's dimensions once, in `.ael/ext/regime.k`. SQLite has two that decide durability.

    import ael

    schema Regime(ael.Regime):
        journal_mode?: ["DELETE" | "TRUNCATE" | "PERSIST" | "MEMORY" | "WAL" | "OFF"]
        synchronous?: ["OFF" | "NORMAL" | "FULL" | "EXTRA"]

Then list the regimes in `holds_in` on an `Invariant`. A `Requirement` has no `holds_in`.

    ael.Invariant("wal_commit_durable") {
        title = "WAL commit durable"
        statement = "A transaction whose commit returned to the caller survives power loss."
        scope = [ref.Component("wal")]
        holds_in = [ext.Regime {journal_mode = ["WAL"], synchronous = ["FULL", "EXTRA"]}]
    }

- Within a regime, every field you set must match. A field matches if the system's value is one of those listed. Leave out a field that makes no difference.
- `holds_in` lists alternatives, and any one is enough. When two modes need different settings, give each its own regime.
- Omit `holds_in` when the guarantee always holds. A regime that lists every value of a field is not a condition.
- Add a field when some guarantee holds for one value and not for another. Tuning settings such as cache sizes do not belong: they change speed, not what the system promises. `lint/unused-regime-field` reports a field that no `holds_in` sets.
- State the condition in `holds_in` and leave it out of `statement`, so the two cannot disagree.

`ael diff` treats a narrower `holds_in` as a breaking change, because the guarantee now covers less.

## Numeric limits

Write a limit in the `statement` of the requirement or invariant that promises it. Give the number, its unit or percentile, and the load it applies to. Bind the benchmark that exercises the limit to the same entity.

    ael.Requirement("bounded_confirm_latency") {
        title = "Bounded confirm latency"
        statement = "Payment confirmation completes within 400 ms at p99 under peak load."
    }

    impl.Bind(ref.Requirement("bounded_confirm_latency")) {
        verifiers = [impl.Symbol("bench_confirm_p99_peak")]
    }

- Copy the number from a source such as an SLO, a quota or a benchmark threshold. "Completes quickly" gives a reader nothing to check a change against.
- Put two limits that can fail separately in two entities, each with its own benchmark.
- AEL does not run the benchmark or compare its result with the limit. `ael diff` lists a changed limit as a reworded `statement` for review, whether it became looser or tighter.

## Checked, pinned or reviewed

- **Checked.** `ael doc rules` lists everything the engine compares with the code. Schema `check:` blocks, including those in `.ael/ext/`, validate declarations without reading source code.
- **Pinned.** AEL knows that an anchored signature, a verifier or a labeled section exists and has not changed. It does not know that a test passes. When you report on a change, say whether the verifiers ran.
- **Reviewed.** Ordering, partial failure, retries, idempotency, and every `pre`, `post` and `statement` are prose. Confirm them against the source.

## Binding claims to code and tests

An entity lists its bindings in `binds`, after its other fields, with at most one `Bind` per pack. `impl.Bind` holds the code anchors, verifiers and gaps. `security.Bind` holds the security classification and needs the `security` pack.

- Anchor each guard, state mutation or synchronization point that an entity names. There is no quota.
- In `verifiers`, bind the smallest existing test that would fail if the claim broke. Do not bind a whole test directory when one test or one `@ael-label` section does the work.
- Read the assertion before writing `purpose`. “Tests settlement” says little. “Submits unequal totals and asserts that the journal length stays unchanged” names a regression the test catches. Even a passing restart test can miss acknowledgment before sync. That needs a test that holds sync pending and checks that no confirmation escapes.
- For a requirement, invariant or operation, put an `impl.Gap` in `impl.Bind.gaps` to name an untested regression. Keep any `verifiers` entries that cover other parts of the claim.

## A worked slice

The slice below adds a `ledger` component to a spec that already declares `accounts` and `api` and owns their files. See the scratch project in `ael doc onboarding` for those declarations. The code defines `posting::Ledger` and `balance::read_balance`, and the tests define `settlement::rejects_unbalanced_entry`. The ledger acknowledges a posting before it is durable when sync is off, so durability needs a regime. Save its dimension in `.ael/ext/regime.k`.

```kcl
import ael

schema Regime(ael.Regime):
    """
    Settings a ledger guarantee can depend on.

    Attributes
    ----------
    sync_mode : list[str], optional
        Whether the ledger waits for fsync before it acknowledges a posting. Set at boot.
    """
    sync_mode?: ["off" | "full"]
```

Save the slice in `.ael/ledger/ledger.k`.

```kcl
import ael
import ael.impl
import ael.ref
import ext

ael.Requirement("offline_posting") {
    title = "Offline posting"
    statement = "Importers can post balanced entries without linking or running the HTTP server."
}

ael.Interface("posting_api") {
    mechanism = "api"
    compatibility = "backward-compatible within v1"
    title = "Posting API"
    statement = "Accepts balanced double-entry posting batches and exposes read-only balance queries."
}

ael.Assumption("fsync_persists_to_media") {
    title = "fsync persists to media"
    statement = "The filesystem preserves data across power loss after fsync returns successfully."
    if_broken = "Acknowledged ledger entries can vanish after an unexpected reboot."
}

ael.Invariant("balanced_double_entry") {
    category = "safety"
    title = "Balanced double entry"
    statement = "Debits and credits balance in every entry the ledger accepts."
    scope = [ref.Component("ledger"), ref.Component("accounts")]
}

ael.Invariant("durable_before_ack") {
    category = "consistency"
    title = "Durable before ack"
    statement = "The ledger waits for fsync to succeed before acknowledging a posting."
    scope = [ref.Component("ledger")]
    holds_in = [ext.Regime {sync_mode = ["full"]}]
    assumes = [ref.Assumption("fsync_persists_to_media")]
}

ael.Component("ledger") {
    runtime = "single_writer_service"
    title = "Ledger"
    statement = "Validates and appends immutable double-entry postings before updating account views."
    implements = [ref.Interface("posting_api")]
    satisfies = [ref.Requirement("offline_posting")]
    uses = [ref.Component("accounts", purpose = "Updates account views after an append.")]
    forbids = [ref.Component("api", per = ref.Decision("transport_independence"))]
    preserves = [ref.Invariant("balanced_double_entry"), ref.Invariant("durable_before_ack")]
}

ael.State("journal") {
    owner = ref.Component("ledger")
    access = "owner_only"
    guarantees = {
        durability = "Acknowledged postings survive a process crash. `durable_before_ack` covers power loss."
        isolation = "A reader sees whole postings, never part of one."
    }
    phases = [
        ael.Phase("open")
        ael.Phase("flushing") {statement = "Postings in the batch are not acknowledged yet."}
    ]
    transitions = [
        ael.Transition {
            from = ref.Phase("open")
            to = ref.Phase("flushing")
            via = [ref.Operation("post_entry")]
            condition = "batch debits equal credits"
        }
        ael.Transition {
            from = ref.Phase("flushing")
            to = ref.Phase("open")
            via = [ref.Operation("post_entry")]
            condition = "append and optional fsync complete"
        }
    ]
    title = "Journal"
    statement = "The journal retains every committed posting in the order the ledger accepts it."
    preserves = [ref.Invariant("balanced_double_entry"), ref.Invariant("durable_before_ack")]
}

ael.State("balance_cache") {
    owner = ref.Component("accounts")
    access = "owner_only"
    derived_from = ref.State("journal")
    guarantees = {
        durability = "None. Rebuilt from the journal on boot."
        isolation = "A reader sees every leg of a posting or none of them."
        freshness = "Includes a posting before the ledger confirms it."
    }
    title = "Balance cache"
    statement = "The cache holds account balances derived from committed journal entries."
}

ael.Operation("apply_posting") {
    owner = ref.Component("accounts")
    title = "Apply posting"
    statement = "Applies a committed zero-sum ledger entry's leg deltas to the in-memory balance cache."
    writes = [ref.State("balance_cache")]
    pre = ["Entry has already been appended to `journal`."]
    post = ["Cached balances reflect every leg of the committed entry."]
    preserves = [ref.Invariant("balanced_double_entry")]
}

ael.Operation("post_entry") {
    owner = ref.Component("ledger")
    exposed_on = ref.Interface("posting_api")
    title = "Post entry"
    statement = "The ledger posts balanced entries and rejects unequal totals before writing."
    calls = [ref.Operation("apply_posting")]
    reads = [ref.State("journal")]
    writes = [ref.State("journal")]
    effects = ["io"]
    pre = ["Entry contains at least two legs."]
    post = ["Successful confirmation follows publication of the updated balances."]
    errors = {
        UnbalancedEntry = "Unequal totals fail before I/O and leave state unchanged."
        JournalIoError = "Append or fsync failed. The entry may already exist on disk. Look up its ID before retrying."
    }
    preserves = [ref.Invariant("balanced_double_entry"), ref.Invariant("durable_before_ack")]
}

ael.Operation("read_balance") {
    owner = ref.Component("accounts")
    exposed_on = ref.Interface("posting_api")
    title = "Read balance"
    statement = "Serves point-in-time account balances from memory without blocking or disk I/O."
    reads = [ref.State("balance_cache")]
    effects = { forbids = ["blocking", "io"] }
}

ael.Decision("transport_independence") {
    title = "Transport independence"
    statement = "The ledger validates every posting independently of the transport that submits it."
    rationale = "Offline imports need the same checks as HTTP requests."
    motivated_by = [ref.Requirement("offline_posting")]
    affects = [ref.Component("ledger")]
    rejected_alternatives = { http_validation = "Offline callers would have to duplicate the checks or link the server." }
}

ael.Decision("append_only_ledger") {
    title = "Append-only ledger"
    statement = "The ledger records corrections as reversing entries and preserves the original rows."
    rationale = "Immutable postings keep audit trails and balance replay deterministic."
    affects = [ref.Component("ledger")]
    rejected_alternatives = { in_place_updates = "Overwriting historical rows breaks audit reconciliation." }
}

impl.Bind(ref.Component("ledger")) {
    code = [impl.Glob("src/ledger/**"), impl.Symbol("Ledger")]
}

impl.Bind(ref.Operation("read_balance")) {
    code = [impl.Symbol("read_balance")]
}

impl.Bind(ref.Invariant("balanced_double_entry")) {
    verifiers = [impl.Symbol("rejects_unbalanced_entry") {purpose = "Submits unequal totals and asserts that the journal length stays unchanged."}]
}

impl.Bind(ref.Invariant("durable_before_ack")) {
    gaps = [impl.Gap { reason = "No test holds fsync pending to catch an early acknowledgment." }]
}
```

An anchor takes one argument: a symbol name, glob pattern, file path, label tag or package name. Say what it does for the entity with `purpose` in its block.

Write the short name of a symbol, or `Type::method` for a method. When several declarations share it, `ael check` lists a longer name for each, such as `impl.Symbol("posting::Ledger")`; add those qualifiers only then. Two files that differ only in their extension can leave a declaration without a unique name. Bind such a file with `impl.File`, or mark the code with an `@ael-label` and bind `impl.Label`.

Compare `ael contract src/ledger/posting.rs` with `ael inspect operation.post_entry` to see which claims are bound to code.

## Repo-local extensions

Use `.ael/ext/*.k` for rules specific to your repository. Subclass a core kind, add typed fields and constrain them with a `check:` block. For example, an idempotent endpoint must name its retry header.

The new kind takes its ID as the parameter `_id` and sets `id = _id`, because KCL does not allow a parameter with the name of a field. A subclass of `State` or `Operation` inherits the required field `owner`. Save this schema in `.ael/ext/endpoint.k`.

```kcl
import ael

schema Endpoint[_id: str](ael.Operation):
    id = _id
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

ext.Endpoint("put") {
    owner = ref.Component("api")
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
3. For each risky operation, a reader can trace failure and recovery and identify any gaps in verification.
4. One more entity would change no check result, contract or recorded reason.
5. `ael inspect --kind requirement` and `ael inspect --kind decision` tell a newcomer what the system is for and why its main boundaries exist.
