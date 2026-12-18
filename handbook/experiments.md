# Experiments and evolution

AEL evolves rapidly through real-world experiments and feedback. Expect changes across schemas, CLI flags, language packs, and machine-readable outputs across releases, including patch releases.

## Experimental capabilities

Features marked **Experimental** are under active exploration. Their syntax, symbol naming, import routing, and pin hashes can change substantially without a deprecation window.

- **Active experimental language packs:** Go (`.go`) and Python (`.py`) are currently marked **Experimental** and run automatically on matching files. See `ael doc languages/go` and `ael doc languages/python`.
- Future experiments that change how AEL checks a repository will use explicit opt-in activation documented per feature.

## Pinning and upgrading safely

1. Pin the same `ael` binary version locally and in CI.
2. When upgrading, run the new `ael` binary against your existing `.ael/` spec and `.ael/ael.pins`.
3. Inspect `ael diff` and any pin deltas before adopting the new version. If a base revision no longer compiles under the new CLI, `ael diff` exits 70; review compiler errors and `git diff origin/main HEAD -- .ael/` before approving the upgrade.
4. Run `ael doc` to read documentation matching your installed binary.
