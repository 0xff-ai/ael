---
name: ael-init
description: Design or create the first AEL specification (.ael/) for an existing repository or a new system, from discovery through verification.
---

# Write the first AEL spec

Only create or edit files when asked to write the spec; for questions, audits, reviews, or proposals, stay read-only. If `.ael/` already contains `.k` files, follow `ael skill show edit` instead.

AEL (Agentic Engineering Language) stores a typed KCL specification in `.ael/` that links a system's intent, architecture, behavior, and reasoning to source files, symbols, and tests. `ael check` verifies structure, dependency boundaries, code anchors, and pinned signatures deterministically; it does not run tests or verify whether prose is true.

**Write for an engineer who already has the source code.** Do not paraphrase what a function or file visibly does. Capture what reading a single file—or watching tests pass—cannot tell you: what the system is organised around, how separate mechanisms couple across boundaries, which dependencies are forbidden, why tempting alternatives were rejected, and where guarantees have exceptions or untested gaps. Leave internal implementation choices free to change.

Judge every line against six properties:

- **Faithful.** Every claim holds in the code today, with its exceptions stated.
- **Abstract.** Rewriting internal implementation details without changing observable behavior requires zero `.ael/` edits.
- **Explanatory.** Explains how mechanisms cooperate to produce system behavior, not just what each piece contains.
- **Connected.** Every promise traces to an owner, a concrete behavior, and a test or declared gap.
- **Predictive.** A reader can foresee what a proposed change would break before editing.
- **Economical.** Every entity, sentence, and binding earns its place through understanding or a check.

## 1. Understand the system before writing KCL

Read the docs, entry points, and tests covering the system's hardest boundaries—concurrency, failure recovery, ordering, security, and error handling. Run `ael scan` to inspect build units, live imports, and hotspots (`ael scan --path <prefix>` narrows the view).

Identify the **organising idea**: the core mechanism(s) and cross-component guarantees that explain how the system works and where a local edit could cause a non-local failure. Write this as one concise paragraph—including which areas merit deep modeling now and which should stay ownership-only—before writing any KCL. For a new system without source, work from the agreed design brief.

**For a proposal, stop here.** Return that paragraph, a proposed outline covering intent, architecture, behavior, and reasoning, supporting evidence, and open questions without creating files.

## 2. Establish the architecture skeleton

With authorization, run `ael init` if `.ael/kcl.mod` is missing (it creates only the scaffold, not entities). All `.ael/**/*.k` files compile into one shared graph connected via `ref.*` IDs and may import `ael`, `ael.impl`, `ael.ref`, and `ext.*`—never sibling `.k` files.

In `.ael/system.k`, declare:

- `ael.System`: what the system is, its organising idea, and what the spec intentionally leaves out or models as ownership-only.
- `ael.Term`: any overloaded or project-specific word a newcomer would misread.
- `ael.Component`: one per real architectural boundary—a build unit, package, or distinct runtime/trust layer with its own dependency rules—not individual files, so new files added to an existing package are owned automatically. Bind each with repo-relative `/` `impl.Glob` patterns (logical parent components need no globs). Put vendored, generated, and fixture paths in `[ael] ignore` inside `.ael/kcl.mod`, not test directories—ignored paths are excluded from indexing, so tests under them cannot be bound as symbol verifiers.
- `ael.Extern`: a dependency outside this repository that the spec needs to name, such as a database a component uses or a library only one component may import—not every third-party package. Refer to it with `ref.Extern("<id>")` and bind its packages with `impl.Package`.
- `uses` for actual cross-component dependencies and for the interfaces a component depends on, and `forbids` only for intentional architectural boundaries backed by docs, history, or a `Decision`. Say why on the reference: `per` when the boundary follows from a recorded requirement, invariant or decision, `reason` for a local explanation. An observed absence of imports is not by itself a rule.

Without source files, skip globs, `ael vet`, and bindings. Otherwise run `ael vet` until every production file has an owner and every live cross-component dependency is accounted for.

## 3. Model the load-bearing mechanisms in depth

In `.ael/<subsystem>.k` (or a second file), model the mechanisms identified in Step 1 using the constructs that fit their real risks:

- **Intent:** Choose the kind of each claim with these questions, in order. The first yes decides.
  1. Is it a fact about a system we do not own, true whatever our code does? Put it in the `statement` of that `Extern`. What our code does about it is a separate claim.
  2. Could a single state or step of the running system break it? It is an `Invariant`, even if someone outside imposes it or the promise spans many releases. Give it a `scope` and an entity in that scope that `preserves` it.
  3. Is it an outcome or condition that users, a platform or a policy demand? It is a `Requirement`. Say who imposes it, and link an entity that `satisfies` it.

  If a guarantee holds only under some settings, list them in `holds_in`, such as `holds_in = [ext.Regime {sync_mode = ["full"]}]`, and leave them out of the `statement`. Declare each setting once in `.ael/ext/regime.k`: `schema Regime(ael.Regime):` with a field `sync_mode?: ["off" | "full"]` (see `ael doc authoring`). Leave out tuning settings such as cache sizes, which change no guarantee. Write a numeric limit in the `statement` with its unit or percentile and the load it applies to ("completes within 400 ms at p99 under peak load"), and list the benchmark in that entity's `verifiers`.
- **Architecture:** `Interface` (API, wire, or format contracts), `State` (shared or durable data; declare `phases`/`transitions` for lifecycles and `derived_from` for a copy, cache or index).

  Every `State` has a `guarantees` block that answers what a reader can count on after one kind of event. Write one or two sentences per field.

  | Field | Question | Good | Bad |
  | --- | --- | --- | --- |
  | `durability` (always) | Something fails: what survives? | "Acknowledged writes survive a process crash. Power loss can lose the last second of them." | "Synced to disk." Which writes, and which failures? |
  | `isolation` (always) | Someone else accesses the data at the same time: what can a reader see? | "A reader sees the balances from before or after a posting, never a mix." | "Protected by a mutex." What does the reader see? |
  | `freshness` (only with `derived_from`, and then required) | The source changes: how far behind can the copy be? | "Up to five seconds behind the orders table." | "Invalidated by change events." How old can a value be? |

  - "None. Lost when the process exits." is a good answer. Do not promise more than the code does.
  - Describe what the reader gets, not how the code does it. An answer should stay true if someone replaced the lock, the file format or the refresh job and kept the behavior. Put a mechanism worth recording in `description`.
  - The reader is any code that `access` lets in, including the component itself. Mention a reader outside the system, such as a backup tool, only when the system supports one.
  - `isolation` is about what is visible. That a writer waits, or how long, goes in `description`.
  - Ordering ("delivered in the order they arrive") and retention ("deleted after two weeks") answer none of the three questions. When a reader relies on one, write it as an `Invariant` and list it in the state's `preserves`. When none does, or the `statement` already says it, add nothing.
  - Give a guarantee its own `Invariant` when it has a test, when code outside the component relies on it, or when it holds only under some settings (`holds_in`). List it in `preserves` and keep the answer short: "Acknowledged writes survive a process crash. `durable_before_ack` covers power loss."

  Declare the phases of a lifecycle with `ael.Phase("<name>")` and connect them with `ael.Transition`, whose `from` and `to` are `ref.Phase("<name>")`. Give a phase a `statement` when its name does not tell a reader what is allowed or guaranteed in it, such as `ael.Phase("sealed") {statement = "Accepts no more entries."}`. Leave it out when the name is enough, and never restate the name.
- **Behavior:** `Operation` (only where ordering, side effects, or failure semantics matter: `reads`, `writes`, `calls`, `pre`, `post`, `errors`), `Flow` (multi-step sequences or crash recovery).
  Every `Operation` and `State` names its component in `owner`. Its ID is unique within its kind across the whole spec, so pick a name that says what it acts on: `append_entry`, not `append`.
- **Reasoning:** `Decision` (`rationale`, `affects`, `rejected_alternatives`), `Tradeoff` (competing commitments), `Assumption` (`if_broken` stating what fails if the premise breaks).

Follow five rules while reading the code:

1. **Draft while the code is in front of you.** Write each entity immediately after reading its implementation; batching KCL from memory drops subtle branches and exceptions.
2. **Separate promises from rules, and distinguish neighboring cases.** Put the promise in a one-sentence `statement`; put the settings a guarantee depends on in `holds_in`, and other conditions, exceptions, and rules in `description` without repeating `statement`. Whenever related paths diverge (timeout vs. explicit error, retry vs. abort, feature enabled vs. disabled), state the condition separating them and each outcome.
3. **Falsify your own claims and scope absolutes.** For every claim, ask when it is false, check the code, and record the exception. Scope absolutes ("no lock protects the log", not "nothing locks"). Use concrete, claim-shaped IDs (`validate_in_ledger`, not `ledger_rules`). Leave rationale open if neither docs nor history support it.
4. **Complete every claim you open.** Treat any passing mention of a flag, command, or fallback path as a claim: state its actual behavior and exceptions completely, or omit it.
5. **Keep one editorial owner on large repositories.** Vet `.ael/system.k` first. If you delegate subsystem investigation or drafting to subagents, keep one editor responsible for unifying terminology and cutting redundant entities or tests.

## 4. Bind public contracts and verify test claims

Write the bindings of an entity in the entity itself, as its last field: `binds = [impl.Bind {code = [...], verifiers = [...], gaps = [...]}]`. An entity has at most one `impl.Bind`, so add new anchors to the one it has.

Find exact anchor names with `ael scan --path <file> --anchors`. Write the short name (`impl.Symbol("append")`, or `Type::method` for a method), and add qualifiers (`impl.Symbol("wal::append")`) only when `ael check` reports an ambiguity.

- **Code anchors:** Bind public entry points and types (or cross-module entry points where nothing is exported publicly). Leave private helpers unbound and describe their role in prose—`ael pin` hashes bound signatures, so binding private helpers turns harmless internal refactors into spurious check failures.
- **Test verifiers:** Read each test to its end before binding it by symbol name. State in `purpose` *only* what its assertions actually prove. If a broken implementation could still pass the test, keep the partial verifier and add an `impl.Gap` naming the regression that would escape; omit the verifier if it proves none of the claim.

## 5. Verify, prune, and stress-test

1. **Check and pin.** Without source files, run `ael check --strict </dev/null` and resolve all findings. With source files, run `ael vet`, then `ael check --strict </dev/null` and fix findings, then run `ael pin`, review every delta, and recheck strictly. Expect exit 0 for a brand-new `.ael/` not yet in Git history; if the base commit already tracked `.ael/`, `ael check` exits 3 (`spec/readonly`) so a human can review and accept the spec change—leave exit 3 intact and never bypass it.
2. **Inspect what future editors will see, and cut.** Run `ael contract <file>` on the three busiest files. Then take three tasks a developer might bring, search for each with `ael map <keyword>...` in that developer's words, and fix the titles and statements that keep the right entity out of the first five. Because engineers run `ael contract` before editing, each contract should fit roughly one screen and make non-local hazards immediately obvious. Cut every entity, sentence, and binding whose removal loses neither understanding nor a check.
3. **Test both protection and refactor freedom.** Imagine three realistic mistakes on this codebase (such as a forbidden layer import, a subtle state-ordering bug, or a dropped guard) and confirm `ael check` blocks them or `ael contract <file>` puts the relevant rule in front of an editor. Then confirm that rewriting internal helpers inside a component requires zero `.ael/` edits.
4. **Run an adversarial fact-check.** Authors routinely miss edge cases or overstate what a test proves. Give a fresh agent only `.ael/` and the source code—none of your notes—and ask it to find claims the code contradicts, unstated exceptions, and tests whose assertions do not support their `purpose`. Verify every finding against the code and fix what holds (if you cannot start a second agent, note that explicitly).

Report what is modeled in depth, what is ownership-only, declared gaps, and open questions. Offer to open the Workbench (`ael serve` or `ael serve --tailscale`).

## Example

`sum_sides` is a private helper described in prose and left unbound so internal rewrites require zero `.ael/` edits.

```kcl
import ael
import ael.impl
import ael.ref

ael.System {
    title = "Ledger"
    statement = "Double-entry ledger recording balanced postings in an append-only log."
    description = "All write rules live in the ledger, never in a transport. Reporting is ownership only."
}

ael.Term {
    title = "Posting"
    statement = "An atomic debit/credit entry appended to the ledger log."
    avoid = ["transaction"]
}

ael.Requirement("offline_import") {
    title = "Offline import"
    statement = "Bookkeepers can import postings from the command line while the API is down."
}

ael.Assumption("durable_fsync") {
    title = "Storage honors fsync"
    statement = "Committed log blocks survive power loss once fsync returns."
    if_broken = "Acknowledged postings can vanish after crash recovery."
}

ael.Decision("validate_in_ledger") {
    title = "Validate in the ledger"
    statement = "Balance validation lives in the ledger so every transport passes through it."
    rationale = "A second transport or CLI importer would bypass validation in the HTTP layer."
    motivated_by = [ref.Requirement("offline_import")]
    affects = [ref.Component("ledger"), ref.Component("api")]
    assumes = [ref.Assumption("durable_fsync")]
    rejected_alternatives = {validate_in_api = "Each transport would repeat the check and drift."}
}

ael.Invariant("log_is_balanced") {
    title = "Log is balanced"
    statement = "Every posting in the log has equal debits and credits."
    description = "Exception: historical postings loaded by the migration importer are trusted and not rechecked."
    scope = [ref.Component("ledger")]
    assumes = [ref.Assumption("durable_fsync")]
    binds = [
        impl.Bind {
            gaps = [impl.Gap {reason = "The migration importer exception is untested."}]
        }
    ]
}

ael.Component("api") {
    title = "API"
    statement = "Translates external requests into ledger operations."
    uses = [ref.Component("ledger", purpose = "Submits postings.")]
    binds = [impl.Bind {code = [impl.Glob("src/api/**")]}]
}

ael.Component("ledger") {
    title = "Ledger"
    statement = "Owns posting rules and the append-only entry log."
    forbids = [ref.Component("api", per = ref.Decision("validate_in_ledger"))]
    binds = [impl.Bind {code = [impl.Glob("src/ledger/**")]}]
}

ael.State("entry_log") {
    owner = ref.Component("ledger")
    title = "Append-only entry log"
    statement = "Persists accepted postings in commit order until sealed."
    access = "owner_only"
    guarantees = {
        durability = "Accepted postings survive a crash and power loss."
        isolation = "A reader sees whole postings, never part of one."
    }
    phases = [
        ael.Phase("open")
        ael.Phase("sealed") {statement = "Accepts no more postings."}
    ]
    transitions = [ael.Transition {from = ref.Phase("open"), to = ref.Phase("sealed"), via = [ref.Operation("seal_log")]}]
    preserves = [ref.Invariant("log_is_balanced")]
    binds = [impl.Bind {code = [impl.Symbol("EntryLog")]}]
}

ael.Operation("post_entry") {
    owner = ref.Component("ledger")
    title = "Post entry"
    statement = "Appends one balanced posting to an open log, or rejects it and writes nothing."
    description = "Sums debit and credit sides before writing. Unbalanced postings and writes to a sealed log fail without mutating the log."
    writes = [ref.State("entry_log")]
    errors = {
        unbalanced = "Writes nothing; caller may correct and retry."
        log_sealed = "Writes nothing; caller must open a new epoch."
    }
    satisfies = [ref.Requirement("offline_import")]
    preserves = [ref.Invariant("log_is_balanced")]
    binds = [
        impl.Bind {
            code = [impl.Symbol("post_entry")]
            verifiers = [impl.Symbol("rejects_unbalanced_entry") {purpose = "Returns unbalanced error when debits differ from credits."}]
            gaps = [impl.Gap {reason = "No test reads the log after rejection, so a partial write would still pass."}]
        }
    ]
}

ael.Operation("seal_log") {
    owner = ref.Component("ledger")
    title = "Seal log"
    statement = "Closes the active log epoch so later postings are rejected."
    writes = [ref.State("entry_log")]
    binds = [
        impl.Bind {
            code = [impl.Symbol("seal_log")]
            gaps = [impl.Gap {reason = "No test verifies postings fail after sealing."}]
        }
    ]
}
```

Use `ael doc <Kind>` for schema fields, `ael doc rules` for diagnostics, and `ael doc authoring` for extended guidance. For recurring repo-specific rule patterns, define a subclass in `.ael/ext/*.k`. If the installed CLI differs, follow `ael skill show init`.
