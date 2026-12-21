---
name: ael-init
description: Propose, design or write the first AEL spec for an existing repository or a new system, including initializing .ael/.
---

# Give people and agents a shared model of the system

A newcomer and a coding agent should be able to explain the same user journey from the spec. Who needs it? Which parts cooperate, what happens on failure and why does the design work this way? That shared account also reveals promises a local edit could silently break.

Cover the system's main responsibilities and how they fit together. Keep an entity if it clarifies the explanation, guides a decision or changes a check. A directory listing alone does none of these.

Work from the repository root. A scaffold without authored entities is a starting point. For an existing model, see `ael skill show edit`. Questions, reviews and proposals stay read-only across skills. For a proposal, return the model in the conversation without initializing anything.

Use the first model to discuss what should change before anyone implements it. If someone asks for reload without restarting, show the proposed requirement, who can trigger reload and which readers see the new configuration. Ask what readers should see after rejection if the brief leaves it open. Keep proposed behavior distinct from what exists today.

**Without source**, use the agreed brief for the model. Skip source discovery, code and test anchors, vet and pins. Compile and inspect the graph with `ael map` and `ael check </dev/null`, then report what awaits implementation.

## Reconstruct the system

Use representative journeys to connect the four facets. Go deep where callers rely on an external commitment, consequences cross boundaries or a local rule hides a subtlety such as precedence or cancellation. Stop digging when the boundary, failure behavior, enforcement point and evidence are clear, or name what remains unknown.

Check index blind spots early. When `ael scan` warns of a partial index, run `ael scan --section fidelity` and `ael features` to see unparsed files, unsupported languages, unresolved imports and language-pack limits so you compensate directly in source.

**Intent.** Start from users and outcomes so accidental structure doesn't become a requirement. Read product docs, examples, schemas, CI jobs and public docstrings. Use `ael scan --symbols` to find overlooked entry points. Check hypotheses against code and tests. Preserve confirmed promises and report violations separately. For descriptive defaults, follow the implementation and flag stale examples.

**Architecture.** Sketch which components cooperate, which interfaces they share and who owns state. Compare them with build units, imports, cycles and co-change in `ael scan`. Use `ael scan --path <dir> --include-boundary-edges` for scoped subsystems and `ael scan --refs <target>` to follow re-exports, barrels and aliases. Which reverse dependency would make a supported use impossible? A one-way import alone cannot justify a prohibition.

**Behavior.** Follow a request through success and failure in source. Locate the first visible change, acknowledgment and retry boundary. Where outcomes compete, establish which wins. Trace what the caller receives, what survives failure and whether processing continues. Check defaults, empty inputs and partial success against assertions.

- **Bypass.** Can another entry point reach the same write without the guard? Use `ael scan --refs <target>` as an import-level lead across aliases and re-exports, then check same-package paths, trait or dynamic dispatch, callbacks and macros in source.
- **Blind spot.** What plausible regression would escape the assertions? Use `ael scan --anchors --path <path>` and `ael scan --tests` to locate candidate test entries and macro suites. An import suggests a relationship. Trace whether the test exercises the path, then read the assertion to see which outcome it checks.
- **Over-spec.** Would a correct alternative violate the wording? Keep the observable guarantee. Read error and cleanup paths directly to confirm ordering and state visibility on failure.

**Reasoning, throughout.** Follow ADRs, comments, commits and reverts to the incident or constraint behind a choice. Give each `Decision` a sourced `rationale` and `affects`. Record documented `rejected_alternatives`, competing commitments as `Tradeoff` and external premises as `Assumption`. Leave unknown motives open.

## Author the graph when requested

Run `ael init` if `.ael/kcl.mod` is missing. It auto-detects common vendored, generated and fixture paths into `[ael] ignore`; add globs with `ael init --ignore GLOB` or `[ael] ignore` in `.ael/kcl.mod`. Check `ael features` for compiled packs and language capabilities (enable packs with `ael init --pack security`) and `ael doc kcl.mod` for manifest options. Keep a small model in `.ael/system.k`. When subsystems have distinct responsibilities or authors, keep shared declarations at the root and give each subsystem a directory such as `.ael/storage/storage.k`, linking declarations through stable `ref.*` IDs. Agree on shared IDs, ownership and final integration before dividing authoring work. Use `.ael/ext/*.k` only when a repeated domain-specific rule needs typed fields and a deterministic `check:` that the built-in schemas cannot express—identify a concrete invalid declaration the extension would reject before adding it; otherwise use the built-in kinds (see `ael doc authoring`). Batch schema lookups in one call with `ael doc Operation State Flow impl.Bind` for field details.

- Give production code meaningful `Component` owners. In `impl.Bind.code`, `impl.symbol` outranks `impl.file`, then the narrowest `impl.glob` wins. Keep re-export files owned. Run `ael vet` on draft ownership before declaring `uses` so accidental coupling stays visible. Give each `Forbid` a `reason` or governing `per`.
- State each promise once. Link outcomes to `Requirement` with `satisfies`. Scope hard limits as `Constraint` (which requires `category`) and enduring properties as `Invariant` with an in-scope preserver. Source numeric bounds; give each `Measure` a `unit` and `scope`.
- Model distinct caller contracts as `Operation`. Declare relevant `reads`, `writes`, `calls` and `effects`; use `effects = { forbids = ["blocking", "io"] }` when a hot path must stay free of a hazard. Explain recovery in `errors`. Scope conditional guarantees with `when`. Use `Flow` where order across operations matters.
- Give each `Decision` a sourced `rationale` and non-empty `affects`.

## Bind only what the evidence supports

Find exact anchors and candidate test verifiers with `ael scan --anchors --path <file-or-dir> --match <name>`. For each consequential operation, reconcile three things: the public caller-facing entry points and defaults whose signatures carry the promise across a boundary, the enforcing implementation, and the entry point exercised by the selected verifier. Check alternate execution paths—parallel, fallback, error, batch and protocol-adapter siblings—and review `ael vet --section surfaces` to spot overlooked public wrappers or sibling methods on already-modeled types without pinning trivial getters. Prefer additional anchors on an existing operation when the caller contract is unchanged; add a distinct operation when failure behavior, batching, context resolution or protocol translation differs. Attach verifiers and gaps where the assertion is most specific (usually operations and invariants); `ael vet --section obligations` tracks indirect evidence on requirements through their realizers, so add direct requirement verifiers only for independent end-to-end claims rather than duplicating operation bindings. Keep partial `verifiers` alongside specific `gaps`. A gap records missing verification. Report known defects separately. For a macro suite with no indexed test entry, put `impl.file` in `verifiers` with a `purpose` naming the assertion (never `@ael-label` in test-role files).

Suppose the team agrees that rejection must leave the active configuration unchanged. The `config` component owns `src/config/**`, where `Config::reload` lives in `src/config/reload.rs`. The test checks the error but never reads back the configuration, so the invariant gets its own gap.

```kcl
import ael
import ael.impl
import ael.ref

ael.Requirement("reload_without_restart") {
    title = "Reload without restarting"
    statement = "Operators can apply a new configuration to a running process."
}

ael.Invariant("keep_active_config") {
    title = "Keep the active configuration"
    statement = "After a rejected reload, readers still see the previous configuration."
    scope = [ref.component("config")]
}

ael.Component("config") {
    title = "Configuration"
    statement = "Loads, validates and publishes the active configuration."
}

ael.Operation(ref.component("config"), "reload") {
    title = "Reload configuration"
    statement = "Validates and applies a replacement configuration."
    effects = ["io"]
    errors = {invalid = "Reports invalid input so the caller can correct and retry."}
    satisfies = [ref.requirement("reload_without_restart")]
    preserves = [ref.invariant("keep_active_config")]
}

impl.Bind(ref.component("config")) {
    code = [impl.glob("src/config/**")]
}

impl.Bind(ref.component("config").operation("reload")) {
    code = [impl.symbol("Config::reload", "src/config/reload.rs")]
    verifiers = [impl.symbol("rejects_invalid_config", purpose = "Asserts an invalid-input error.")]
}

impl.Bind(ref.invariant("keep_active_config")) {
    gaps = [impl.Gap {reason = "Publishing the rejected value before returning the error would escape the test."}]
}
```

## Check the model and explain it back

Review `ael vet`, `ael vet --section obligations` and `ael vet --section surfaces`, then run `ael check --strict </dev/null`. Resolve findings apart from `pin/needs-update` on a fresh spec and pending human review. Before finalizing prose, reconcile overlapping conditions, winning precedence, caller return/error values, state survival or cleanup and the exact assertion each verifier checks, eliminating contradictions across requirements, operations, invariants and flows. When delegating exploration, require exact source locations, symbol names, error variants, state transitions and assertion boundaries rather than prose summaries. For code or test anchors, run `ael pin`, inspect every delta and recheck strictly. Expect exit 0 for a fresh spec. When the base protects `.ael/`, leave exit 3 with only `spec/readonly` for human acceptance. Run affected project tests separately. AEL checks bindings without executing tests.

Read `ael map`, `ael inspect --kind requirement` and, where source exists, `ael contract <file>` for a consequential path. Explain the journey back using the spec alone. Could a newcomer predict the exact outcome of a consequential failure and identify the signatures protecting that path? Report consequential omissions, contradictions, verification gaps and test results.

If the installed CLI differs, follow `ael skill show init`.
