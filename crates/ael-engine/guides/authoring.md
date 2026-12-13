# Authoring

Write down what a caller can rely on, what an editor must preserve and why a tempting change would break it. Start with a change you would reject in review. Name the rule it breaks and the evidence you would point to. If a sentence changes no decision, cut it.

## KCL syntax cheat-sheet

Start each file with `import ael`, `import ael.impl` and `import ael.ref` on separate lines. Reference an operation through its component with `ref.component("c").operation("op")`. There is no top-level `ref.operation(...)`.

| Where | KCL syntax |
| --- | --- |
| Operation declaration | `ael.Operation(ref.component("c"), "op") { title = "Append", statement = "Adds an entry to the journal." }` |
| Inside a rule or operation gated by an existing setting | `when = [ael.ConfigGate { config = ref.component("c").config("mode"), any_of = ["write"] }]` |
| Component ownership | `impl.Bind(ref.component("c")) { owns = [impl.glob("src/journal.c")] }` |
| Operation implementation and test | `impl.Bind(ref.component("c").operation("op")) { code = [impl.symbol("append", file = "src/journal.c")], verified_by = [impl.symbol("test_append", file = "tests/journal.c")] }` |
| Inside the component that uses storage | `uses = [ael.Use(ref.component("disk")) { purpose = "Stores entries." }]` |
| Inside the component that forbids a dependency | `forbids = [ael.Forbid(ref.component("ui")) { reason = "Recovery runs without a display." }]` |

## Write one contract

For existing code, follow `ael doc onboarding` to establish ownership. For a new project, run `ael init` if needed and write the agreed boundaries in `.ael/system.k` before implementing them. Run `ael check`. Add `impl.Bind` entries as code and tests land.

1. **Trace the outcomes.** Follow each return, including a no-op, a skipped step and a deferred attempt. For a write, distinguish acceptance, a completed write, a scheduled sync, a completed sync and a reply. Queuing a reply does not establish delivery. Check each failure under the same modes. If one mode exits, restrict the retry rule to the modes that return.
2. **Try to break each promise.** Change the mode, force an early return or make the last step fail. When two conditions can hold together, check which one decides the result. Try neither as well. If a setting permits a skip only while a job runs, try the setting with and without that job. If callers can force progress, try that too. Read each `post` and `errors` entry on its own. A condition on the first entry does not qualify the next one.
3. **Choose where the fact belongs.** Start with the operation and its result. Add a field only if removing it would lose a check, an answer, a relationship or a reason. If you move a promise to an invariant, replace the clause with a `preserves` link. Keep the condition on the rule it limits. A setting's statement names what it controls. Leave the outcomes on the operation or invariant.
4. **Read the assertion.** What could a broken implementation do and still pass this test? If the claimed regression could pass, leave the claim unbound and report the gap. A test name, a comment and a nearby file are leads. None establishes what the test observes.
5. **Read the result as an editor.** Compare `ael contract <file>` with the draft. Check the component, setting, operation, invariant and binding purposes. Use `ael inspect <id>` for details the contract leaves out. If two clauses give the same answer, keep the one with the right scope and delete the other. Keep independent causes, consequences, exceptions and reasons, even when they take more words.

For example, “reserves space, advances the cursor and increments a counter” tells an editor how a queue works today. Leave out counters, allocation choices, log messages and call counts unless a caller depends on them. Keep public names, protocol constants and limits when a caller must know them.

Suppose the queue looks up an accepted key before it checks capacity. “A full queue rejects every submission” fails on a retry. Write “At capacity, the queue rejects new keys and returns the original receipt for a known key.” Now check the timing. A server that sends a receipt without waiting for the worker can still reply after a fast worker finishes. Try both orders before promising either one. See `ael doc Operation --full` for the contract.

## Find the missing condition

Suppose your first draft says “The API waits for a successful journal sync before every confirmation.” Trace the response back through the ledger. Try to make the sentence false.

| Path you find | What changes in the draft |
| --- | --- |
| The ledger can confirm a posting in `off` mode without syncing. | Put `when` on the guarantee. The operation still works in both modes. |
| The server restarts in `full` mode. A retry returns a result saved in `off` mode without another write. | Limit the guarantee to a **new** posting. The mode alone is insufficient. |
| A new posting in `full` mode reaches the journal, but sync fails. | Keep the missing confirmation and uncertain outcome in `errors`. Tell the caller how to retry safely. |
| The ledger waits for sync, but the API could send a reply early. | Check both operations. Link each to the same invariant only after confirming the order on both paths. |

Use the paths to correct the draft. Leave the table out of the spec. The worked example below states the guarantee once. Its `when` carries the mode, its statement carries the runtime condition and `assumes` names the storage premise.

## Choose the fields

Read `ael doc <Kind>` for field types, defaults and checks. Use `ael doc Documented` for the fields every entity inherits. A template lists your choices. Leave optional fields out until you have a distinct fact to put there.

| Question | Where to put the answer |
| --- | --- |
| What must the caller do before calling? | `pre`. A mode switch, an internal lock and a branch the callee handles are not caller duties. |
| What else does a successful return guarantee? | `post`. Say which normal returns qualify. A routine skip or deferral belongs with the normal outcomes. |
| How can it fail? | `errors`. Distinguish rejection, uncertain completion and an unrecoverable failure. Keep the caller's remedy with the failure. |
| Which configuration enables it? | `when` on the narrowest applicable operation, flow, invariant or constraint. Keep runtime conditions in that entity's statement. |
| Which code runs or state changes? | `calls`, `reads`, `writes` and `effects`. Declare direct effects where they occur. AEL follows calls to check forbidden effects. |
| What must stay true across edits? | Give an `Invariant` a nonempty `scope`. Name one operation if only that operation is bound. Link each enforcer with `preserves`. Use `assumes` for a premise outside their control. |
| Why does a boundary exist? | Cite the same `Constraint`, `Decision` or `Invariant` with `Forbid.per` wherever it governs. Add a local `reason` only for a distinct restriction. |
| What would a different design cost? | Keep the rationale and documented alternatives on a `Decision`. Do not copy the guarantee or invent a rejected alternative. |

A setting can change a result while the operation stays available. Gate the affected guarantee or describe the outcome where it differs. A switch that permits a skip gives one reason to skip. Turning it off need not force progress. Check the other guards before writing “only” or “will”.

If two guarantees can fail independently, keep both. Suppose only writers can publish and decoders cannot access the journal. Allowing a decoder to read breaks the second rule alone. Allowing an auditor to publish breaks the first alone. Keep each invariant and its `preserves` links. Give their shared reason once on the governing constraint or decision.

`ConfigGate.any_of` lists exact strings. `"2-128"` means that literal value. For a count, describe the supported range on `Config` and state when the restriction applies, such as “while workers are active”. Verify when the setting is read. Omitting `set_at` selects `"boot"`. If the available source cannot establish the timing, leave out the `Config` declaration, keep the condition in the guarantee and report the gap. Never guess a default.

## Decide how much to describe

- Give each component a responsibility and each operation a distinct caller contract. A command or plugin can have external callers even if no operation calls it. Keep a command's exit behavior or a benchmark's reported result. A sample that only demonstrates registration may need just a component binding. Check where each runs before applying an extension with a default executor.
- Keep a simple read simple. A wrapper with the same obligations as its target can share that operation's code bindings. Split a write from recovery if they have different triggers, failure outcomes or evidence.
- If startup selects between a snapshot and a journal, give each path its own `Flow.when`. List the steps and `recovers` targets for that path. A journal may contain a snapshot, so the snapshot reader itself can still run on both paths. Run `ael inspect flow.<id>` for each branch. Check the trigger, restored state and failure behavior. Use `on_error` only if failure actually invokes another operation or flow.
- Declare `State` when ownership, sharing, lifetime, consistency or transitions constrain an edit. Use `Interface` for a public API, wire protocol or file format. Record the compatibility promise once. For a quantitative guarantee, take the value and unit from a real limit or benchmark.
- Put locators in `impl.Bind`. Use `ael scan --path <file> --anchors` to get exact names and `ael doc languages` to check what the language supports. Add `purpose` when it distinguishes the roles of the anchors. If the operation already says “Accepts a batch”, leave that sentence out of `purpose`. “Validates the batch before admission” tells a reader where to look. Omit branch names, helper calls and comments like “Implements the operation.”

## Review the draft

Run `ael audit`. The density line shows links per entity, statement length and how many operations declare typed behavior. Use it to spot gaps. A higher count alone proves nothing.

- For `prose-density`, shorten long claims and link states, conditions and guarantees that the code supports.
- For `redundant-purpose` or `duplicate-claim`, keep the guarantee once. Explain what each binding contributes.
- For `unqualified-universal`, check exceptions and name the condition that limits the promise.
- For `over-granular-ops`, group internal steps by caller-visible outcome.

Use `ael audit --only density` or read the listed JSONL. Fix the draft and run `ael audit` again. Check resolved findings against coverage. Record justified exceptions with `ael audit keep <id> --reason "..."`. An edit to the subject reopens the finding. Review reasons with `ael audit report`. Run `ael check` separately for structural errors.

## Check the evidence

Read the observations in time order. Suppose a test samples a queue length, waits for a reply and checks `before != after`. A decrease passes. A change after the reply also passes. The test establishes a difference between the samples. It cannot establish growth, cause or ordering.

If asked what a test shows, first answer in your report. Give the observation and its limits. That completes the request even if there is no binding.

Would you keep the obligation if this test disappeared? If the test is the only evidence of intent, decide whether a caller actually relies on the behavior. Do not create a requirement or invariant just to hold a test. Before linking it, hide `purpose` and read the target's full statement. If the assertion could pass while the claim fails, leave out the binding.

For an ordering claim, look for a test that holds the write open and fails if a reply arrives before release. Check which event it holds. A pending write and a pending sync test different promises.

Use the smallest relevant `verified_by` anchor. If a suite has no indexed test symbols, use `impl.file` with a `purpose` that names the case and the observation. For example, “Rejects an unbalanced batch and checks that the journal is unchanged.”

When a requirement, constraint or invariant relies on one test file, `ael audit --only evidence --file <path>` shows the claim even if the file has no `purpose` yet. It also shows operations with explicit conditions or outcomes. Check the assertion before adding a purpose. Keep sound bindings even when listed. For other bindings, run `ael inspect <id>` and read “Verify after editing”.

Identify the operation whose result the test checks. A test can submit a job to fill a queue, then assert that the next submission fails. That checks rejection when full. It says nothing about the first job's receipt or completion. Leave those claims unbound to this test.

Check each purpose against the assertion. A test that checks only the rejection code can pass after a partial write. Leave the journal guarantee unbound to that test. If a required invariant lacks evidence, keep the invariant, leave the warning visible and report what is missing. Do not change its category or turn it into an assumption to pass a check.

## Worked example

A ledger accepts postings through a versioned API. Every API route that confirms a new posting must honor the same sync policy as the ledger's write operation. An offline importer also uses the ledger and accounts, so neither can depend on the HTTP server. The ledger updates balances through the interface that accounts implements. The settlement test checks that unequal debit and credit totals leave the journal unchanged.

Put this example in `.ael/system.k`. The bindings assume the named Rust declarations under `src/ledger` and `src/accounts`, the HTTP server under `src/api` and the test in `tests/settlement.rs`.

```kcl
import ael
import ael.impl
import ael.ref

ael.Constraint("offline_import") {
    category = "platform"
    title = "Offline import"
    statement = "The importer must run without the HTTP server or its dependencies."
    scope = [ref.component("ledger"), ref.component("accounts")]
}

ael.Interface("posting_api") {
    mechanism = "api"
    compatibility = "Existing v1 clients can submit batches unchanged."
    title = "Posting API"
    statement = "Clients submit batches under a unique entry ID."
}

ael.Interface("balance_api") {
    mechanism = "api"
    title = "Account balances"
    statement = "Readers see either all legs of a posting or none."
}

ael.Component("api") {
    title = "HTTP server"
    statement = "Accepts posting requests from remote clients."
    uses = [ael.Use(ref.component("ledger")) { via = [ref.interface("posting_api")] }]
}

ael.Component("ledger") {
    title = "Ledger"
    statement = "Maintains the authoritative record of postings."
    implements = [ref.interface("posting_api")]
    uses = [ael.Use(ref.component("accounts")) { via = [ref.interface("balance_api")] }]
    forbids = [ael.Forbid(ref.component("api")) { per = [ref.constraint("offline_import")] }]
}

ael.Component("accounts") {
    title = "Accounts"
    statement = "Serves balance queries during settlement."
    implements = [ref.interface("balance_api")]
    forbids = [ael.Forbid(ref.component("api")) { per = [ref.constraint("offline_import")] }]
}

ael.Config(ref.component("ledger"), "sync_mode") {
    set_at = "boot"
    values = ["off", "full"]
    title = "Sync policy"
    statement = "Selects the journal sync policy for new postings."
}

ael.Assumption("sync_survives_power_loss") {
    title = "Storage barriers"
    statement = "The storage device honors completed syncs across a power loss."
    if_broken = "Confirmed entries can disappear after a reboot."
}

ael.Invariant("balanced_double_entry") {
    category = "safety"
    title = "Balanced postings"
    statement = "Only batches with equal debit and credit totals enter the journal."
    scope = [ref.component("ledger")]
}

ael.Invariant("durable_before_ack") {
    category = "consistency"
    title = "Durable confirmation"
    statement = "Confirm a new posting only after a successful journal sync so the confirmed posting survives power loss."
    scope = [ref.component("ledger").operation("post_entry"), ref.component("api")]
    when = [ael.ConfigGate { config = ref.component("ledger").config("sync_mode"), any_of = ["full"] }]
    assumes = [ref.assumption("sync_survives_power_loss")]
}

ael.State(ref.component("ledger"), "journal") {
    form = "log"
    persistence = "disk"
    concurrency = "append_only"
    title = "Journal"
    statement = "Replay reconstructs the posting history in commit order."
}

ael.State(ref.component("accounts"), "balance_cache") {
    form = "cache"
    derived_from = ref.component("ledger").state("journal")
    invalidation = "Apply each committed posting and rebuild on startup."
    title = "Balance cache"
    statement = "Queries can proceed without reading the journal."
}

ael.Operation(ref.component("accounts"), "read_balance") {
    interface = ref.interface("balance_api")
    title = "Read balance"
    statement = "Returns the latest committed balance."
    reads = [ref.component("accounts").state("balance_cache")]
    effects = { forbids = ["blocking", "io"] }
}

ael.Operation(ref.component("accounts"), "apply_posting") {
    interface = ref.interface("balance_api")
    title = "Apply posting"
    statement = "Publishes the updated balances to readers."
    pre = ["The caller has committed this entry to the journal."]
    writes = [ref.component("accounts").state("balance_cache")]
}

ael.Operation(ref.component("ledger"), "post_entry") {
    interface = ref.interface("posting_api")
    title = "Post entry"
    statement = "Records a batch under its entry ID."
    calls = [ref.component("accounts").operation("apply_posting")]
    writes = [ref.component("ledger").state("journal")]
    effects = ["io"]
    post = ["The new balances are visible before confirmation."]
    errors = {
        UnbalancedEntry = "The caller can correct and resubmit the batch without changing its ID."
        JournalIoError = "No confirmation. The append may have succeeded before sync failed. Look up the entry ID before retrying."
    }
    preserves = [ref.invariant("balanced_double_entry"), ref.invariant("durable_before_ack")]
}

ael.Decision("reversing_entries") {
    title = "Corrections"
    statement = "Correct a posting by adding a reversing entry."
    rationale = "Auditors must be able to reproduce earlier balances."
    governs = [ref.component("ledger").state("journal")]
    rejected_alternatives = { edit_in_place = "Changing a past entry would change the result of earlier audits." }
}

impl.Bind(ref.component("api")) { owns = [impl.glob("src/api/**")] }
impl.Bind(ref.component("accounts")) { owns = [impl.glob("src/accounts/**")] }
impl.Bind(ref.component("ledger")) {
    owns = [impl.glob("src/ledger/**")]
    code = [impl.symbol("posting::Ledger")]
}
impl.Bind(ref.component("ledger").operation("post_entry")) {
    code = [impl.symbol("posting::post_entry")]
}
impl.Bind(ref.component("accounts").operation("read_balance")) {
    code = [impl.symbol("balance::read_balance")]
}
impl.Bind(ref.invariant("balanced_double_entry")) {
    verified_by = [impl.symbol("settlement::rejects_unbalanced_entry")]
}
```

The read needs no `post`. The write has one because a caller could otherwise receive confirmation while balances were stale. The two `preserves` links let the reader find the other guarantees. Repeating “confirmation follows sync” in `post` would incorrectly promise a sync in `off` mode. The settlement assertion could pass if the server confirmed before sync. Leave that claim unbound until you have evidence.

Declare the call to `apply_posting` once, on `post_entry`. Run `ael contract src/ledger/posting.rs` to see it under the dependency on accounts. Keep `via` because the ledger relies on the balance API. Use `Use.parts` for other obligations, such as a setting the ledger depends on even when it makes no call.

## Extend only for a check you need

Name a specific bad declaration the core schema accepts. Write a valid case and a failing one. Keep an extension only if a check rejects the bad case or a consumer needs the structured value. A nonempty paragraph can still be wrong.

- **Worker access.** Check forbidden reads as well as writes. Check direct writes, syncs and renames against the local I/O effects. Trace delegated work through `calls`. For an example that accepts both forms of `effects`, see the worker handoff in `ael doc onboarding`.
- **Settings.** Use `Config.set_at` for runtime changes. A second mutability flag can disagree with it. Check the setting's definition and update path. A read at startup alone tells you nothing about later updates.
- **Formats.** Put the reader's version limits and upgrade promises in `Interface.compatibility`. Keep framing and corruption rules, including when a checksum is optional. Keep a separate version field if a check needs it, for example to reject a writer that emits version 2 when readers accept only 3 and 4.
- **Generated tables.** Find the definitions, generator and any defaults added at runtime. Bind the source or generator on the interface with `impl.Bind.code`. If a command family includes a read and a write, one set of argument counts, flags and permissions can misrepresent both. Keep distinct obligations on the affected commands. Check exceptions such as writes that must stay local.

Before removing an extension field, try each bad declaration the old check rejected. Show which check rejects it now. A file binding locates the source. It cannot replace a check on the values inside it.

This API accepts two request headers as retry keys. A retryable endpoint that names `Retry-After` would give clients no way to identify a repeated request. Put the schema in `.ael/ext/endpoint.k`.

```kcl
import ael

schema Endpoint[comp: ael.ComponentRef, slug: str](ael.Operation):
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    component: ael.ComponentRef = comp
    subtype = "endpoint"
    idempotent: bool = False
    idempotency_header?: str
    check:
        idempotency_header in ["Idempotency-Key", "X-Request-ID"] if idempotent, "idempotency_header must name an accepted retry key"
```

A component-owned kind sets both `id` and `component`. A top-level kind takes `[slug: str]` and sets `id = slug`. In a `check:` block, `expr if cond` tests `expr` only when `cond` holds.

Use the kind in `.ael/api/endpoints.k`.

```kcl
import ael.impl
import ael.ref
import ext

ext.Endpoint(ref.component("api"), "put") {
    title = "Submit posting"
    statement = "Repeating a confirmed request with the same key returns the original result."
    calls = [ref.component("ledger").operation("post_entry")]
    preserves = [ref.invariant("durable_before_ack")]
    idempotent = True
    idempotency_header = "Idempotency-Key"
}
impl.Bind(ref.component("api").operation("put")) {
    code = [impl.symbol("http::put_entry")]
}
```

Run `ael contract src/api/http.rs src/ledger/posting.rs`. Both operations preserve the same guarantee. Check that the gate, the exception for retries and the storage premise are visible in both contracts. The settlement test covers rejection. It cannot catch an early reply.

Change the header to `Retry-After` in a scratch copy. `ael check` must reject it. The check compares declarations. Read the implementation and test the behavior separately.

## Review and finish

Run `ael audit`. Read every finding. Remove internal names from prose when a binding already locates the code. Keep an essential public name unchanged. Review the rendered contract again after revising. Can a reader find the owner, boundaries, outcomes, conditions, evidence and any remaining gap?

For a scoped draft, report uncovered files separately. Do not expand ignores. When finalizing, review the bindings, run `ael lock` and then `ael check --strict --depth`. See `ael doc workflow` for review and acceptance. Report resolved references, tests you actually ran and claims you checked by reading separately. Stop adding detail when it would change no check, answer or design decision.
