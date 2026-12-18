# Trust model and CI

Once `.ael/` is committed to Git, AEL treats the specification and `.ael/ael.pins` as read-only during routine coding edits.

## Local protection (`spec/readonly`)

- `ael check` compares `.ael/` against the base revision (`HEAD` by default). Any unaccepted edit under `.ael/` exits 3 (`spec/readonly`).
- Bound verifiers are protected the same way: changing a pinned test fails `drift/verifier-modified` until `ael pin` rewrites `.ael/ael.pins`, which itself triggers `spec/readonly`.
- During coding tasks, agents must never bypass `spec/readonly` or edit `.ael/` or pinned tests to silence a failure. Stop and escalate the proposed change to a human reviewer.

## Human acceptance routes (reviewers only)

- Single check: `ael check --allow-spec-edit` (or confirm at the interactive prompt).
- Single Git commit with pre-commit hook: `git -c ael.allowSpecEdit=true commit`.
- Claude Code session: start with `AEL_ALLOW_SPEC_EDIT=1` (ignored by standalone `ael check`).

Acceptance clears only `spec/readonly`; all architectural, binding, and drift rules still apply.

## The CI gate

Local acceptance is self-declared. Real enforcement lives in CI and branch protection:

1. Pin the `ael` CLI version locally and in CI.
2. Require `CODEOWNERS` review on `/.ael/`, `/.github/`, and the CI gate script.
3. Run the gate on the merge commit against the current target branch tip (substitute the actual target branch for `main`):

```sh
set -e
git fetch origin refs/heads/main:refs/remotes/origin/main
git merge-base --is-ancestor origin/main HEAD
ael diff --base origin/main --fail-on-breaking HEAD
ael check --allow-spec-edit --incremental --base origin/main --strict
```

- `ael diff --fail-on-breaking` fails on structural breaks and unwaived blocking drift.
- `--allow-spec-edit` in CI lets the job evaluate proposed spec and code changes together; branch protection and `CODEOWNERS` supply the human approval.
- Drop `--incremental` once the baseline is clean to enforce the full check on every PR.
