---
name: ael-understand
description: Explain how a system works, its architecture and ownership, or why; trace change impact or review a code diff against AEL commitments (read-only).
---

# Build a shared understanding

Give a human reader and the next agent a common account of what the system is for, how its parts cooperate, what users observe and why the design took this shape. Use the project's own terms. Pair them with stable AEL IDs and source locations so either reader can follow the same evidence.

Stay read-only across skills. If no authored spec exists, say so and answer from docs, code, tests and history without initializing anything. For an audit of the spec itself see `ael skill show edit`. For a first-spec proposal see `ael skill show init`.

## Choose the scope

Start at the named target. Batch known IDs with `ael inspect <id> <id>` or paths and symbols with `ael contract <file> <file#symbol>`. Stop expanding once the evidence answers the question.

- **Orientation.** For an unfamiliar system, use `ael map` for boundaries and `ael inspect --kind requirement` for outcomes. Trace one request to its visible result, including state ownership, failure and a consequential design choice.
- **A design question.** Use `ael inspect <id> --full` only for missing links or anchors. Compare `ael history <id>` with ADRs and implementation history. Label inferred motives.
- **A file or symbol.** `ael contract <file>` accepts multiple paths, planned files and specific symbols (`file#Type::method` or `--symbol`). Check the actual symbol's owner, governing rules, inline decisions, forbidden dependencies and effects, pins and verifiers. A shared file can have several owners.
- **Live structure.** Use `ael scan` for whole-repo structure or `ael scan --path <dir>` for the relevant subsystem.

## Test the explanation against the code

Use `ael scan --refs <target>` for importers across aliases and barrels. Read error paths directly. Locate runnable verifiers with `ael scan --anchors --path <path>`. Review missing or imprecise bindings with `ael challenge --evidence`. Check what they assert.

Respect index honesty limits. Imports do not prove runtime invocation. Use `ael scan --section fidelity` for this repository's unparsed files and unresolved imports, and `ael features` for static language-pack limits such as same-package references, trait dispatch or macros. Compensate in source when an empty list could hide indirect paths.

For a proposed change, explain how the same journey would differ. Identify the commitments it preserves, the ones it challenges and the design choice behind the difference. To draft revised AEL claims, see `ael skill show edit` and keep the proposal read-only.

## Reviewing a patch

Compare the patch with callers' expectations. Use `ael diff --impact` for working-tree changes or `ael diff --base <merge-base> HEAD --impact` for a committed PR to trace changed symbols to obligations, verifiers, gaps, decisions, boundary crossings and unmodeled files. Check affected contracts on both sides of changed boundaries. Look for evidence behind weakened claims, removed anchors and repinned verifiers even if the diff succeeds. Where permitted, run `ael check </dev/null`. Add `--incremental` only to isolate new findings on a noisy base.

Lead with the answer or the most consequential finding. For a defect, give the trigger, affected caller and observable effect. Cite entity IDs and `file:line` locations. Keep declared promises, observed behavior, assertions and remaining uncertainty distinct. Say which tests actually ran. Show both sides of a discrepancy and what evidence would resolve it.

If the installed CLI differs, follow `ael skill show understand`.
