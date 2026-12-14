# Workflow

This guide covers what happens after `.ael/` is committed: how a spec change is accepted, when to lock, what CI runs, and how to carry a migration across several pull requests.

## Changing the spec

`.ael/` is read-only against the base, so a spec change has to be accepted. `ael check --help` says how to accept one in a check, and `ael hook install --help` says how in a commit. Two things follow that the help does not spell out.

- Accepting a change accepts the change under `.ael/` and nothing else. Every other rule still applies to it.
- `git commit --no-verify` skips the check along with the question. Do not use it to get a spec change through.

When you rename an entity, update all references in the same commit. Stable statements or code and test bindings help `ael history` trace the old ID. Delete an entity when the thing it describes is gone. The spec describes the system as it is now.

## Locking

A `drift/*` error blocks the check. The warnings `lock/needs-update` and `verify/rerun-required` ask you to refresh the lock or rerun affected tests. Warnings fail `--strict`.

Run `ael lock` when you mean to change something the lock records: the signature of an anchored symbol, a verifier, or an `@ael-label` section. Run it also after you bind something new, because `ael check --strict` fails while a binding is not locked.

`ael lock` prints one line for each thing that changed. This is what it prints after an edit to a bound test file:

```console
$ ael lock
ael lock: wrote .ael/ael.lock — 1 entities (1 signatures, 1 verifiers, 0 labels)
delta:     1 changed (review each one)
  - verifier file `src/storage/wal.test.ts` on `operation.storage::append` (updated)
```

Each line is a protection you are replacing, so read them as a reviewer would. Then accept and commit `.ael/ael.lock` as you would any spec change. `ael diff` lists every re-locked item as review required, so the reviewer of the pull request sees it too.

## The CI gate

Run this on every pull request:

```bash
TARGET="$(git merge-base "origin/$GITHUB_BASE_REF" HEAD)" || exit 1
ael check --allow-spec-edit --strict --base "$TARGET" || exit 1
ael diff --base "$TARGET" HEAD >> "$GITHUB_STEP_SUMMARY"
```

- **The base is the merge base with the target branch.** GitHub Actions sets `GITHUB_BASE_REF` on `pull_request` events. Fetch `origin/$GITHUB_BASE_REF` first. If the merge base cannot be resolved, fail. A fallback to `HEAD` would compare the pull request with itself.
- **`--allow-spec-edit` belongs here.** CI cannot know whether a spec change is wanted. It accepts the change so that the code is checked against the new spec, and leaves the decision to review.
- **`--strict` fails on warnings.** One of them is a binding that nobody locked.
- **`ael diff` is for the reviewer.** It summarizes what the pull request changes in the design. Add `--fail-on-breaking` to fail the job when the pull request weakens the spec; `ael diff --help` lists what counts. That flag fails an intended weakening too, so use it where such a change should need an override.

`ael diff` has one limit. It compiles `.ael/` at both revisions with the `ael` that runs it. When the base does not compile, it prints "refusing to diff", names each compile error in the base, and exits 70. That happens on the pull request that moves the repository to an `ael` with a changed spec language, a renamed field for example.

On that pull request the script fails at its last line, after the check has passed. The reviewer reads `git diff "$TARGET" -- .ael/` in place of the review, and the pull request merges by an override of the required job. The next pull request has a base that compiles.

`ael check` has the same limit in one case: a `Change` that lists `deprecates`, when its own `base` no longer compiles. Finish that migration before the upgrade, or point its `base` at the upgraded commit.

Review is what guards `.ael/`. Put `/.ael/`, `/.github/` and the gate script under `CODEOWNERS`, require Code Owner review, and require this job to pass. Without that, `--allow-spec-edit` accepts whatever the pull request says.

## Checking only new findings

When adopting AEL on a branch with existing errors, run `ael check --incremental --base "$TARGET"`. Only findings absent from the base appear in diagnostics and count toward the exit status. Existing errors alone yield exit 0. A new error yields exit 1, as does a new warning with `--strict`. Spec edits still require acceptance.

## A migration across several pull requests

Some changes cannot land in one pull request: retiring a component while callers still use it, for example. Put a `Change` in `.ael/changes/<slug>.k`. It can deprecate entities, so that no new caller appears. It can also waive one rule for a named scope while the old callers remain. Delete the file in the pull request that finishes the migration, and its waivers go with it.

This example assumes a spec that declares `legacy_signer`, `gateway` and the operation `gateway::refund`, in a repository with a `main` branch.

```kcl
import ael.change
import ael.ref

change.Change("retire_legacy_signer") {
    title = "Retire legacy signer"
    statement = "Move payment signing from legacy_signer to kms_signer."
    rationale = "Static signing keys are retired across two PRs."
    base = "main"
    deprecates = [ref.component("legacy_signer")]
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.component("gateway").operation("refund")]
            reason = "PR 2 migrates the remaining refund caller."
        }
    ]
}
```

A waiver covers the findings attributed to the entities in its `scope`. The operation scope above covers what the operation declares, such as its `calls` and `reads`. A forbidden import is attributed to the component that owns the file, so waiving one takes `scope = [ref.component("gateway")]`.

Adding a change file requires accepting the spec edit. Waivers cannot bypass `spec/*`, `drift/label-modified`, or `drift/verifier-modified`. `ael doc rules` says which.
