---
name: ael-init
description: Create or propose the first AEL spec for a new or existing system.
---

# Create the first AEL spec

AEL models a system and the engineering work around it in `.ael/` (written in KCL). It checks declared relationships and bindings to source code and tests deterministically with zero LLM calls. It neither runs tests nor proves prose.

Work from the repository root. If the repository already has a spec beyond starter files, follow `ael skill show edit`. Write `.ael/` only when asked to create the spec. For a proposal, return the design, evidence, and open questions after step 2 without writing files.

## Find the design

1. Start with what callers depend on. Read public contracts, design decisions, deployment boundaries, and relevant proposals. Separate current commitments from planned work. Identify a plausible edit that could silently break a promise across files.
2. Sketch responsibilities and intended dependencies. For an existing system, test that sketch against `ael scan --path <prefix> --limit 15`, source, tests, and history. For a new system, start from agreed interfaces and constraints. Defer bindings until their targets exist.

## Create and challenge the spec

3. Run `ael init` if `.ael/kcl.mod` is missing. In its `[ael]` section, use `ignore` globs to exclude generated, vendored, and fixture paths from production ownership checks. Matching tests stay indexed for `verified_by`. Excluded directories are never indexed. Draft components in `.ael/system.k`. Assign each indexed production file a meaningful owner via `impl.Bind` with `owns` file globs. Avoid catch-all components.
4. Run `ael vet` (read-only) to compare the draft against actual imports and git co-change. Investigate unowned files, unexpected or missing dependencies, and components that change together. Redraw mistaken boundaries. Explain intended dependencies with `uses`. Justify each `forbids` with a reason or decision. A one-way import alone cannot justify a prohibition.
5. Add detail only at the costliest handoffs and failure boundaries. Capture what a maintainer cannot easily infer locally. Who may change state? When is success safe to report? What survives failure? Use typed `reads`, `writes`, `calls`, `Flow` steps, and `when` conditions, plus repo-local KCL subclasses in `.ael/ext/*.k` (compile-time `check:` blocks on spec fields) for recurring domain constraints. Skip function inventories.
6. Use `ael scan --path <file> --anchors` for exact source and test targets. Bind only tests whose assertions would catch the failure. State missing evidence explicitly.
7. Run `ael check --strict` (`--strict` fails on warnings; `ael vet` reports non-blocking `depth/*` modeling advisories). Inspect `ael contract <file>` on risky paths. Fix defects, run `ael lock` to record hashes of bound signatures, `@ael-label` sections, and verifiers in `.ael/ael.lock`, review every entry, and recheck. Run relevant tests separately.

Once `.ael/` is committed to a protected base, `.ael/` and bound verifiers are read-only during routine edits. Never change the spec or tests to silence failures. When the base contains `.ael/`, unaccepted `.ael/` changes make `ael check` exit 3 until a human accepts them (via `ael check --allow-spec-edit` or its `[y/N]` prompt). Stop for human review; never pass `--allow-spec-edit` or approve the prompt.

Use `ael doc` for the Handbook (`onboarding`, `authoring`) and Reference (`schema`, `impl.Bind`, `languages`, `kcl.mod`). If the installed CLI differs from this file, follow `ael skill show init` from the running CLI.
