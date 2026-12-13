---
name: ael-code
description: Implement, debug, or refactor code in a repository that uses AEL.
---

# Change code with AEL

AEL models a system and the engineering work around it in `.ael/` (written in KCL). It checks declared relationships and bindings to source code and tests deterministically with zero LLM calls. It neither runs tests nor proves prose.

Work from the repository root. If you find only `.ael/kcl.mod` or starter files, follow `ael skill show init` for the first spec. Get authorization before creating it.

## Before editing

1. Run `ael map` and `ael check`. Locate the components involved and their shared constraints. Note and report existing failures separately from any your patch introduces. Leave unrelated drift alone.
2. Run `ael contract <file>` for each path before editing, including tests and planned files. Check ownership (`owns` globs), forbidden imports, locked signatures and `@ael-label` sections, configuration conditions, and bound verifiers. Repeat as the patch grows.
3. Follow relevant IDs with `ael inspect <id>`. Use `ael history <id>` for decisions, rejected alternatives, and active changes. Distinguish descriptive context from active commitments (checked rules like `forbids`, locks, and typed bindings; normative commitments like `Invariant`, `Constraint`, and `Requirement`). A proposal or pending task alone gives no authority to change a contract; an accepted `Change`/`Waiver` only relaxes the specific rule and scope it names.
4. Read code and tests on both sides of the boundary. Identify the promise a local edit could silently break. After a timeout, for example, can the caller safely retry? Check the failure path even when the signature stays the same. For an unowned file or missing verifier, investigate directly and report the gap.

## Implement and verify

5. Reproduce the bug or pin the expected behavior with a focused test before changing the implementation. You may add a new unbound test. Committed `.ael/` and existing bound verifiers are read-only during routine coding. Never change the spec or tests to silence failures. Do not run `ael lock` (which updates recorded hashes in `.ael/ael.lock`).
6. If the task requires changing `.ael/` (for example, adding a production file outside existing `owns` globs), a locked signature or `@ael-label` section, or an existing bound verifier, stop. Explain the conflict, affected IDs, and smallest revision needed. Ask for explicit authorization before following `ael skill show edit`.
7. After editing, run `ael check` and execute the relevant tests with the project's runner. Compare findings with the baseline. Look up `ael doc <rule>`, fix violations in your code, and recheck.
8. Exit 3 means `.ael/` differs from the protected base without human acceptance (via `ael check --allow-spec-edit` or its `[y/N]` prompt). Leave it for human review. Never pass `--allow-spec-edit` or approve the prompt. Report the check result, tests run, any new unbound tests that could close a verifier gap, and remaining uncertainty separately.

Use `ael doc` for the Handbook (`overview`, `workflow`) and Reference (`rules`, `languages`, `commands`). If the installed CLI differs from this file, follow `ael skill show code` from the running CLI.
