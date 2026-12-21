---
name: ael-code
description: Implement, fix, test or refactor code under AEL contracts while preserving protected verifiers, when the intended behavior is already settled.
---

# Change code under a shared contract

Use the system's terms to connect the requested behavior to its owner and callers. A reviewer should be able to see which promise the patch implements and which nearby promises it keeps intact.

Questions, audits, reviews and proposals stay read-only. For a code review see `ael skill show understand`. If no authored spec exists, say so and proceed with the authorized implementation using source, `ael scan` and project tests. Initialize only when explicitly requested.

If the request leaves a consequential promise open, describe the choice against the affected AEL IDs before coding. For a change to the contract itself, use `ael skill show edit` to refine the intended behavior. Continue directly when the active contract already settles the question.

## Know what the edit must preserve

From the repository root, run `ael map` and record the baseline from `ael check </dev/null`. If it already exits 3, identify pending protected changes. Continue diagnosis read-only until the user resolves them or confirms work can proceed alongside them. That confirmation does not accept a spec change. Treat a baseline `pin/needs-update` warning as pre-existing drift; never pin it here.

Read `ael contract <file>` or `ael contract <file#symbol>` before editing each path, including tests and planned files. Batch known paths in one call. Exit 2 means a single target was missing or ambiguous; exit 4 means some items in a batch failed. Inspect failures individually. Check the actual symbol's owner, inherited prohibitions, forbidden effects, inline decision statements, pins and verifiers. Flag unowned production code.

Use `ael inspect <id> --full` and `ael history <id>` when a decision needs deeper rationale. Check active `.ael/changes/*.k` declarations. A waiver covers only its rule and scope. Deprecation blocks new callers. A proposal grants no waiver.

## Find the regression a signature would miss

If reload fails, can another reader already see the rejected value? A test checking only the error would miss that regression.

Use `ael scan --refs <target>` for import-level consumers across aliases and barrels, and `ael scan --anchors` to find linked runnable tests. Read the target's error and cleanup paths and the test assertions directly. Check `ael scan --section fidelity` or `ael features` when index limits could hide same-package paths, trait dispatch or macros, and verify those manually in source.

Reproduce a bug or specify new behavior with a focused failing test first. For a refactor, establish what passes before changing it. Exercise the public boundary. Check the test file's contract before adding a case. Appending a test changes a whole-file verifier.

## Keep the evidence independent

During routine coding, preserve `.ael/`, pinned signatures, protected `@ael-label` regions and bound verifiers. Changing the evidence to fit a patch can hide the regression it was meant to catch. Never run `ael pin` here or accept spec edits.

If a protected change is necessary, identify the affected IDs and smallest revision. With explicit authority to revise it, finish through `ael skill show edit`. Otherwise stop before that change.

Run affected project tests separately, compare `ael diff --impact` and `ael vet --section obligations --changed` against your actual Git diff to inspect touched obligations and any unmodeled or omitted paths (an empty changed-obligations result does not establish that unmodeled files are safe), and compare `ael check </dev/null` with the baseline. Use `ael check --incremental </dev/null` to isolate new findings on a noisy base and `ael doc <rule>` to interpret them. Correct the cause and recheck. On exit 3, preserve pre-existing work, report pending human review and stop.

Report what changed for callers, tests actually run, baseline versus new findings and remaining uncertainty. AEL checks structure and bindings without executing tests.

If the installed CLI differs, follow `ael skill show code`.
