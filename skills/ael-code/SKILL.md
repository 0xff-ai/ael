---
name: ael-code
description: Implement, fix, test or refactor code under AEL contracts while preserving active commitments and protected verifiers.
---

# Change code under AEL contracts

For questions, audits, PR reviews and proposals, leave all files untouched across skill switches, even if `.ael/` is absent or contains only starter files.

AEL binds a system's intent, architecture, behavior and reasoning to code and tests through typed KCL entities in `.ael/`. For reviews, follow `ael skill show understand`.

If `.ael/` is missing or starter-only, report the absence and carry out the authorized fix using source, tests and repository conventions. Initialize only when explicitly authorized (`ael skill show init`).

## Before editing

1. From the repository root, run `ael map` and `ael check </dev/null`. If this baseline exits 3 (`spec/readonly`), report the pending `.ael/` edits and wait for confirmation before changing any file. Record pre-existing findings separately. Leave unrelated drift alone.
2. Run `ael contract <file>` before editing each path, including tests and planned files. Repeat as the patch grows. Note ownership, forbidden imports and effects, locked signatures, locked `@ael-label` sections and bound verifiers. Report unowned production files.
3. `ael inspect <id>` prints the entity and its direct relations. Pass `--full` (`--scope full`) for the 2-hop neighborhood and anchors. Read `ael history <id>` for rationale and rejected alternatives. For new capabilities or changed promises, also run `ael inspect --kind requirement` and `ael inspect --kind decision`.

   Proposals and pending tasks grant no authority to break active commitments. Check each active `Change`. A `Waiver` relaxes only its named rule within its scope. `deprecates` blocks new callers.

4. Read code and test assertions on both sides of each boundary. What promise could a local edit silently break? After a timeout, can the caller safely retry? Trace failure paths even when signatures stay unchanged. Unchecked commitments still apply.

## Implement

5. Keep `.ael/`, its lock and bound verifiers read-only during routine coding. Never run `ael lock` here or weaken a promise to silence a failure. Stop before changing a protected file, locked signature, `@ael-label` section or active commitment.

   A production file outside all `owns` globs or a forbidden import may require a revision. Report the conflict, IDs and smallest necessary source, verifier, spec and lock changes. If already authorized, prepare them under `ael skill show edit`. Otherwise request that authorization.

6. Reproduce the bug or pin expected behavior with a focused test first. You may add unbound tests. Implement the change in the component that owns the responsibility.

## Verify and report

7. Run `ael check </dev/null` and compare against the baseline. On a noisy base, `ael check --incremental` isolates new findings. Still report baseline counts.
8. On exit 3, undo any unintended edit you made under `.ael/`, leave intentional spec edits intact, report pending acceptance, and stop. Every acceptance route belongs to a human, including those printed by the CLI.
9. Consult `ael doc <rule>` for new findings, fix violations and recheck. AEL checks bindings deterministically but neither runs tests nor proves prose. Run affected tests with the project's runner. Report results, new findings and coverage gaps.

If the installed CLI differs, follow `ael skill show code`.
