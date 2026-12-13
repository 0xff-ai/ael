---
name: ael-edit
description: Review an existing AEL spec, propose corrections, or make an authorized revision.
---

# Revise the AEL spec

AEL models a system and the engineering work around it in `.ael/` (written in KCL). It checks declared relationships and bindings to source code and tests deterministically with zero LLM calls. It neither runs tests nor proves prose.

Work from the repository root. If only `.ael/kcl.mod` or starter files exist, follow `ael skill show init`. During routine coding, committed `.ael/` and bound verifiers are read-only. Never change the spec or tests to silence failures.

## 1. Trace the discrepancy

Run `ael map` and `ael check` before editing. Read `ael contract <file>` for affected paths. Follow IDs with `ael inspect <id>` and `ael history <id>`. Trace callers, state owners, and tests across the boundary. Read each verifier's assertions and identify what remains untested.

Is a description stale, has a design decision changed, or does the implementation break a promise? Compare intent with evidence. If the implementation breaks a promise, leave the spec untouched and follow `ael skill show code`. A proposal or work item can explain a direction without changing today's contract.

For a review or proposal, leave files untouched; inspect PR changes with `ael diff --base <merge-base> HEAD` when reviewing a pull request, and report discrepancies with entity IDs, file paths, evidence, and proposed corrections. Flag uncertainty.

## 2. Make the smallest authorized revision

Focus on the relationship or guarantee whose meaning changed. Update only affected relationships, conditions, and reasons. Preserve stable IDs. On rename, repair references in the same commit. Remove a claim only when evidence shows the design intent no longer applies. A failing check alone cannot establish that.

For a system change across pull requests, use a temporary `Change` in `.ael/changes/<slug>.k` (still a spec edit requiring acceptance). Limit any `Waiver` to a waivable rule (see `ael doc rules`), its `scope`, and `reason`, and document in the `Change` when to delete the file. Remove the file when the system change is complete.

## 3. Verify and report

Compare ownership and dependencies against code with `ael vet` (read-only). Resolve targets with `ael scan --path <file> --anchors`. Run `ael check --strict` (`--strict` fails on warnings; `ael vet` reports non-blocking `depth/*` modeling advisories). Treat `drift/*` findings as errors. Review `lock/needs-update` warnings and rerun affected verifiers for `verify/rerun-required`. For new bindings or intentional changes to locked signatures, `@ael-label` sections, or verifiers, run `ael lock` only with authorization to update hashes in `.ael/ael.lock`. Review every delta and recheck. Run relevant tests separately.

Exit 3 means `.ael/` differs from the protected base without human acceptance (via `ael check --allow-spec-edit` or its `[y/N]` prompt). Report the check as blocked pending human review. Never pass `--allow-spec-edit` or approve the prompt.

Run `ael diff` for working tree changes or `ael diff --base <merge-base> HEAD` for a pull request. Reread affected contracts. Highlight weakened guarantees, lost evidence, and outstanding review.

Use `ael doc` for the Handbook (`authoring`, `workflow`) and Reference (`schema`, `rules`, `commands`). If the installed CLI differs from this file, follow `ael skill show edit` from the running CLI.
