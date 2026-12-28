# Workflow

Before editing, run `ael contract <file>`. Afterward, run the tests that guard the affected claims and `ael check`. If a coding task requires changing the committed spec or a pinned verifier, stop and show the human reviewer the affected rule and proposed change. Leave acceptance and re-pinning to the reviewer.

## Changing the spec

`ael check` compares `.ael/` with the base revision, normally `HEAD`. When the base contains a spec, an unaccepted edit exits 3 (`spec/readonly`). Inspect `git diff HEAD -- .ael/` for the text and `ael diff` for the effect on the design and pins.

**For human reviewers only.** Accept an intentional edit after reviewing the diff. Each route has a different scope.

| Scope | How the reviewer accepts the edit |
| --- | --- |
| One check | Answer yes at the terminal prompt or run `ael check --allow-spec-edit`. |
| One commit with the Git hook | Run `git -c ael.allowSpecEdit=true commit`. |
| Claude Code hooks | Start the session with `AEL_ALLOW_SPEC_EDIT=1`. The standalone check ignores this variable. |

Acceptance applies only to the spec edit. All other rules still apply. When renaming an entity, update references in the same commit. Stable statements or bindings help `ael history` trace the old ID. Delete obsolete claims.

## Pinning

Use these commands to see what AEL has pinned before reviewing a change.

| Command | What to look for |
| --- | --- |
| `ael map` | The header reports `pins: present`, `pins: missing` or `pins: unreadable`. Presence alone does not verify the pins. |
| `ael inspect <id> --full` | Anchor badges identify the pinned content with `[PINNED: signature]`, `[PINNED: verifier]` or `[PINNED: label]`. |
| `ael contract <file>` | Check each signature for `no pin file`, `not pinned yet`, `signature pinned` or `signature differs from pins`. |

A `drift/*` error blocks the check. Investigate the changed signature, verifier or `@ael-label` section. A `verify/rerun-required` warning calls for running the affected tests. A `pin/needs-update` warning means the pin file needs refreshing, for example after adding a binding. Warnings fail `--strict`.

Run `ael pin` for intentional changes and review each delta. Here is the excerpt it prints after an edit to a bound test file.

```text title="ael pin"
delta:     1 changed (review each one)
  - verifier file `src/storage/wal.test.ts` on `operation.storage::append` (updated)
```

Open the test diff. In this example the edit emptied the test body. Restore the test and run it before deciding whether the pin file needs to change. Review `.ael/ael.pins` like any other spec edit. `ael diff` marks re-pinned items as requiring review.

## The CI gate

Pin the CLI version. Check the proposed merge tree against the **current target branch tip**. A stale fork point can miss a rule added since the pull request opened. Fetch enough history to confirm the merge includes the tip. If the target advances, rebuild the merge and rerun the gate.

Use `CODEOWNERS` to assign reviewers for `/.ael/`, `/.github/` and the gate script. Protect the target branch by requiring both a passing CI job and Code Owner approval. Pull request authors cannot approve their own spec changes.

For a pull request targeting `main`, run these commands on the merge commit. Substitute the actual target branch for `main`.

```sh
set -e
git fetch origin refs/heads/main:refs/remotes/origin/main
git merge-base --is-ancestor origin/main HEAD
ael diff --base origin/main --fail-on=breaking HEAD
ael check --allow-spec-edit --incremental --base origin/main --strict
```

- `ael diff --fail-on=breaking` fails on structural breaks and unwaived blocking drift. Items marked for review can still pass.
- Use `--fail-on=review-required` instead to also fail on review-required items: re-pinned or removed verifiers, signatures and labels, contract text edits (including a state's `guarantees` and the `statement` of a phase), added verification gaps, and waivers that are new, wider, reworded, or hiding a finding. It is opt-in. AEL records no approval, so that is your CI's job: once a reviewer approves, go back to `breaking`.
- In CI, `--allow-spec-edit` lets the job check the proposed spec and code together. Without it, an edit to a committed spec exits 3 even when intentional. The flag grants no review approval.
- `ael check --incremental --base origin/<target-branch>` reports findings absent from the target tip. With `--strict`, new warnings also fail. Existing spec errors can prevent code verification. Resolve those first. On a clean baseline, drop `--incremental` to enforce the full check.

### Upgrading AEL

`ael diff` compiles both revisions with the installed CLI. If the base no longer compiles, the diff exits 70. Review the compiler errors and `git diff origin/main HEAD -- .ael/` before approving the upgrade. A `Change` with `deprecates` also needs a compilable `base`. Finish that migration first or point its base at a compatible commit.

## A migration across several pull requests

To retire a component while callers still use it, put a `Change` in `.ael/changes/<slug>.k`. Deprecate the component to block new callers and waive a rule for the remaining caller. Delete the file and its waivers when the migration ends.

This example assumes a spec that declares `legacy_signer`, `gateway` and an operation `refund` owned by `gateway`, in a repository with a `main` branch.

```kcl
import ael.change
import ael.ref

change.Change("retire_legacy_signer") {
    title = "Retire legacy signer"
    statement = "Move payment signing from legacy_signer to kms_signer."
    rationale = "Static signing keys are retired across two PRs."
    base = "main"
    deprecates = [ref.Component("legacy_signer")]
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.Component("gateway").operation("refund")]
            reason = "PR 2 migrates the remaining refund caller."
        }
    ]
}
```

A waiver covers the findings attributed to the entities in its `scope`. The operation scope above covers what the operation declares, such as its `calls` and `reads`. A forbidden import is attributed to the component that owns the file, so waiving one takes `scope = [ref.Component("gateway")]`.

Adding a change file requires human review. Check `ael doc rules` for waiver eligibility. Rules such as `spec/*`, `drift/label-modified` and `drift/verifier-modified` cannot be waived.
