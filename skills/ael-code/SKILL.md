---
name: ael-code
description: Implement, fix, test or refactor code under AEL contracts while preserving protected verifiers, when the intended behavior is already settled.
---

# Change code under a shared contract

Use the system's terms to connect the requested behavior to its owner and callers. A reviewer should be able to see which promise the patch implements and which nearby promises it keeps intact.

Questions, audits, reviews and proposals stay read-only. For a code review see `ael skill show understand`. If no authored spec exists, say so and proceed with the authorized implementation using source, `ael scan` and project tests. Initialize only when explicitly requested.

If the request leaves a consequential promise open, describe the choice against the affected AEL IDs before coding. For a change to the contract itself, use `ael skill show edit` to refine the intended behavior. Continue directly when the active contract already settles the question.

## Know what the edit must preserve

When the request does not name exact files or crosses unfamiliar boundaries, start with `ael map` first — its component globs, `!forbids`, and invariants locate the owning files and rules before grepping. When targets are already known, batch them in one `ael contract <file#symbol> ...` (pass a bare `<file>` only for whole-file or new-file edits, not alongside `<file#symbol>` for the same file). Record the baseline with `ael check </dev/null`. On exit 3, identify pending protected changes. Stay read-only until the user resolves them or confirms work can proceed alongside them. That confirmation does not accept a spec change. Never pin pre-existing drift.

Check the contract for every path before editing. Exit 2 means a missing or ambiguous single target. On exit 4, inspect failed batch items individually. Check ownership, inherited prohibitions, forbidden effects, decisions, pins and verifiers. Flag unowned production code.

Batch related IDs in `ael inspect`. Add `--full` only for missing evidence and use `ael history <id>` for unresolved rationale. Check active `.ael/changes/*.k`. Waivers cover only their rule and scope. Deprecation blocks new callers. A proposal grants no waiver.

## Find the regression a signature would miss

If reload fails, can another reader already see the rejected value? A test checking only the error would miss that regression.

Use `ael scan --refs <target>` for importers across aliases and barrels. Find runnable tests with `ael scan --anchors --path <path>`. Read error paths, cleanup and assertions. If index limits could hide same-package paths, trait dispatch or macros, consult `ael scan --section fidelity` or `ael features` and verify in source.

Reproduce a bug or specify new behavior with a focused failing test first. For a refactor, establish what passes before changing it. Exercise the public boundary. Check the test file's contract before adding a case. Appending a test changes a whole-file verifier.

## Keep the evidence independent

During routine coding, preserve `.ael/`, pinned signatures, protected `@ael-label` regions and bound verifiers. Changing the evidence to fit a patch can hide the regression it was meant to catch. Never run `ael pin` here or accept spec edits.

If a protected change is necessary, identify the affected IDs and smallest revision. With explicit authority to revise it, finish through `ael skill show edit`. Otherwise stop before that change.

Run affected project tests separately. Never treat green `ael check` or `ael diff --impact` as runtime proof — if the test runner or dependencies are unavailable, still run a build, typecheck, or minimal runtime smoke check when possible. Compare one `ael diff --impact` (no `--stat` flag; it already includes touched obligations, verifiers, gaps and unmodeled paths) with the Git diff; use `ael vet --section obligations --changed` only when you need the full filtered ledger. Compare `ael check </dev/null` with the baseline. Add `--incremental` only to isolate new findings on a noisy base. Interpret findings with `ael doc <rule>`, correct the cause and recheck. On exit 3, preserve pre-existing work, report pending human review and stop.

Report what changed for callers, tests actually run, baseline versus new findings and remaining uncertainty. AEL checks structure and bindings without executing tests.

If the installed CLI differs, follow `ael skill show code`.
