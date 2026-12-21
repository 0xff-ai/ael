---
name: ael-edit
description: Audit an existing AEL spec, turn a requested change into an AEL proposal, or prepare an authorized revision of its claims, bindings, verifiers and pins (read-only until authorized).
---

# Make a change in meaning reviewable

A maintainer should be able to tell what callers could rely on before, what they can rely on now and why. Preserve the shared vocabulary and links that let people and agents trace that change.

Audits, reviews and proposals stay read-only across skills. If no authored spec exists, report that and stop the audit. For a requested first spec, see `ael skill show init`.

## Shape a request before implementation

Use stable IDs to show what changes for callers, who owns it and why. For each consequential operation, state which condition wins, what the caller observes, and what state survives failure. Qualify guarantees by mode. Put each behavioral fact and coverage gap in one authoritative place.

For “reload without restarting,” offer a concrete proposal that makes the timing choice visible.

> Amend `operation.config::reload` so requests starting after success see the new configuration. In-flight requests finish with their original configuration to avoid mixing settings. Keep `invariant.keep_active_config` on rejection. Test with one request held open across a reload and another started afterward.

Does the user need even in-flight requests to switch? Resolve choices like this before coding. Keep unsettled alternatives in the conversation. A proposal alone grants no permission to edit files or accept protected changes.

## Diagnose the disagreement

Batch affected paths and symbols in `ael contract <file> <file#symbol>` and IDs in `ael inspect <id> <id>`. Use `ael map` for unfamiliar boundaries, `--full` on inspect for missing evidence and `ael history <id>` for rationale. Compare `ael diff --impact` or `ael diff --base <merge-base> HEAD --impact` with the edits, especially removed anchors, unmodeled files and changed assertions.

| Evidence | Response |
| --- | --- |
| Code violates a confirmed promise | Keep the claim. Show the failing path and consequence. For an authorized implementation fix, see `ael skill show code`. |
| A description or binding went stale | Confirm the current default, owner, `effects` or enforcing callable. Correct the description, effects or anchor. A budget needs independent authority before its limit can change. |
| Intent or a decision changed | Identify the source of the change, affected consumers and new failure semantics. Surface unresolved choices for a maintainer. |
| A test checks only part of a claim | Keep the useful verifier. Describe the missed regression in `gaps`. Remove a verifier only when it supports none of the claim. |
| The model omits an important journey | Connect the outcome, responsible components, behavior and documented rationale. Use `ael doc authoring` for examples. |
| A tool upgrade changed the finding | Consult `ael doc rules`, `ael doc languages`, `ael doc schema` or `ael doc kcl.mod` before revising intent. |

Use `ael vet`, `ael vet --section obligations` and `ael vet --section surfaces` to prioritize missing, broad, broken or overlooked evidence. After `ael diff --impact`, narrow obligations with `--changed` and review unmodeled files separately. Reconcile caller, implementation and verifier entry points with `ael scan --anchors --path <path>`. Read runnable tests and assertions. A helper may never run independently. For a macro suite without an indexed entry, use `impl.file` with a precise `purpose`. Check `ael scan --section fidelity` when parsing or import resolution could hide an edge.

Reserve `impl.Gap` for missing verification of a requirement, constraint, invariant or operation. Report known defects separately. For an audit, finish with IDs, paths, evidence, consequences and the smallest remedy.

## Prepare the authorized revision

Run `ael check </dev/null` before writing. If it already exits 3, identify pending protected changes. Stay read-only until the user resolves them or confirms work can proceed alongside them. Acceptance remains with the human reviewer.

Revise the authorized spec before implementation. Coordinate approved source and verifier edits. Preserve IDs or repair every reference on rename. Follow `satisfies`, `preserves` and `when` through dependent claims. Update `Decision.affects` and rationale. Record rejected alternatives with documented costs. Reuse `.ael/ext/*.k` schemas. Extend only to reject a concrete invalid declaration with a deterministic `check:`.

For staged migrations use `ael doc workflow`. A temporary `Change` can block new callers with `deprecates`. Give each waiver a reason and scope it to the entity charged with the rule. Remove the change file when the migration lands.

## Verify and hand off

Resolve anchors with `ael scan --anchors --path <file-or-dir>`. Revisit `ael vet` for boundary changes and `ael vet --section obligations` for evidence changes. Run affected project tests separately. Inspect every finding from `ael check --strict </dev/null`, even on exit 3.

Investigate drift before repinning. Run `ael pin` only for approved pin changes. Compare every delta with source and test diffs. Stop and report unrelated deltas. Recheck strictly after edits and review `ael diff --impact` and affected contracts.

A protected spec revision is ready for human acceptance when `ael check --strict </dev/null` exits 3 with only `spec/readonly` remaining. Never accept it yourself. Report changed IDs, weakened or removed guarantees and their evidence, pin deltas, test results and outstanding blockers.

If the installed CLI differs, follow `ael skill show edit`.
