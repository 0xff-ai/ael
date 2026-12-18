# Skills and hooks

`ael setup` wires agent skills into a repository, and `ael hook install` enforces `ael check` automatically at edit, stop, and commit boundaries.

## Agent skills

AEL ships four focused skills embedded in the binary. Run `ael setup` to initialize `.ael/` and install them, or `ael skill install` to install or refresh the skills alone:

- `ael-understand`: Explain a system's purpose, architecture, behavior, or rationale, assess change impact, or review a pull request against `.ael/`.
- `ael-init`: Design or create the first AEL spec for an existing repository or a new system, from discovery through verification.
- `ael-edit`: Audit an AEL spec, propose a revision, or prepare authorized changes to existing claims, code, verifiers, and pins for human review.
- `ael-code`: Implement, fix, test, or refactor code under AEL contracts while preserving active commitments and protected verifiers.

Inspect any skill in full offline with `ael skill show <name>` (for example `ael skill show ael-code`), or list available skills with `ael skill list`.

## Hooks

Install hooks per target without overwriting unrelated configuration:

```sh
ael hook install claude-code     # Claude Code session-start, post-tool-use, and stop hooks
ael hook install git-pre-commit  # Git pre-commit check on the staged snapshot
ael hook install pi              # pi agent extension hooks
ael hook install all             # Claude Code and Git pre-commit
```

Pass `--dry-run` to preview the files that would change, `--global` for user-level agent settings, and `ael hook status` to inspect installed hooks.

### Lifecycle events

Agent hooks (`claude-code` and `pi`) run at three points:

- **`session-start`:** Injects the repository's compact AEL orientation context when a session starts.
- **`post-tool-use`:** Runs targeted contract and boundary checks after file edits so violations are caught immediately.
- **`stop`:** Runs `ael check` before the agent finishes a turn and blocks completion if a boundary, binding, or protected spec rule fails.

The **`git-pre-commit`** hook checks the staged Git snapshot so broken boundaries or unaccepted spec edits do not slip into local commits.

## Read-only spec protection during agent runs

When the base revision contains `.ael/`, hooks enforce `spec/readonly`: edits under `.ael/` or to pinned verifiers fail with exit code 3. During routine coding tasks, agents must not bypass this protection; if a task requires changing the spec or a pinned verifier, the agent stops and hands the proposed change to a human reviewer. See `ael doc workflow` for human acceptance commands and CI gating.

## Running without the daemon

Hooks start or reuse the worktree daemon by default for sub-second checks. Set `AEL_NO_DAEMON=1` in the environment (or pass `--no-daemon`) to run every hook in-process. This is recommended for hermetic tests and ephemeral CI runners.
