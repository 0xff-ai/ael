# Spec-first development

Use `.ael/` to define boundaries, invariants, and decisions before code lands. Human reviewers approve the architectural shape in `.ael/`; coding agents implement within those contracts.

## Workflow

1. Run `ael init` at the repository root to create `.ael/kcl.mod`.
2. Declare the core `Requirement`s, `Component`s, `Interface`s, `Invariant`s, `Operation`s, and governing `Decision`s in `.ael/system.k` (or `.ael/<subsystem>/*.k`).
3. Run `ael check` to validate schema types, references, and declared graph rules (`arch/forbidden-dep`, `arch/visibility`, `arch/state-access`, `behavior/forbidden-effect`).
4. Commit `.ael/` so subsequent edits treat the specification as read-only (`spec/readonly`, exit 3).
5. As source files and tests land, add `impl.Bind` entries (`owns`, `code`, `verified_by`), review the binding diff, and run `ael pin` followed by `ael check --strict`.

## Guardrails before code exists

- `uses`, `forbids`, `calls`, `reads`, `writes`, `effects`, and `Decision` links are checked immediately at spec compile time, even before files exist.
- Leave `impl.Bind` out until the target paths or symbols exist; an `owns` glob matching zero files fails `bind/broken-anchor`.
- Use `impl.Gap` in `impl.Bind.unverified` to record known untested guarantees while implementation is underway.
- Install hooks (`ael hook install claude-code`, `ael hook install git-pre-commit`) so agents orient with `ael contract <file>` and cannot weaken the committed spec during implementation.
