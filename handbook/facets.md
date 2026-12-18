# The four facets

AEL represents a repository's **intent, architecture, behavior, and reasoning** as 13 core entity kinds in the `ael` package. Each facet captures a distinct question about the system so claims stay separated and cross-referenced rather than collapsed into prose.

## Intent

Intent says what the system is for and what it must uphold (`ael.intent`):

- `Requirement` — A capability or outcome the system delivers today, optionally tied to quantitative `bounds`.
- `Constraint` — A hard external, platform, resource, security, compatibility, or policy boundary in force today.
- `Invariant` — A property that must always hold, scoped to entities and optionally gated by `when` or backed by `assumes`.
- `Measure` — A named comparable quantity (with `unit` and `scope`) referenced by `Bound` or `TradeoffSide.measures`.

## Architecture

Architecture identifies the system's parts, contracts, and state boundaries (`ael.arch`):

- `Component` — A bounded subsystem, crate, package, service, or external dependency. Declares `uses`, `forbids`, `implements`, `consumes`, `satisfies`, and `preserves`.
- `Interface` — A named boundary contract: API surface, wire protocol, durable format, plugin ABI, or stream.
- `State` — A component-owned durable store, WAL, cache, stream, in-memory model, IR, pool, or state machine with `phases` and `transitions`.

## Behavior

Behavior describes how components interact, execute, and fail (`ael.behavior`):

- `Operation` — A coarse boundary entry point or operation family owned by a `Component` (`<comp>::<slug>`), declaring `calls`, `effects`, `reads`, `writes`, `pre`, `post`, and `errors`.
- `Flow` — A multi-component pipeline, reconciliation loop, periodic loop, or crash-recovery path composed of typed `Step` entries.
- `Config` — A compile-time, boot-time, or dynamic configuration knob that alters behavior, invariants, or tradeoffs via `ConfigGate` (`when`).

## Reasoning

Reasoning records why the system took this shape so future edits do not repeat rejected paths (`ael.reasoning`):

- `Decision` — An active architectural choice in force today, with `rationale`, `rejected_alternatives`, `motivated_by`, and `governs`.
- `Tradeoff` — A structural tension between competing commitments (`improves` vs `degrades` sides).
- `Assumption` — A load-bearing unverified premise relied on by an `Invariant`, `Decision`, or `Tradeoff`, along with `if_broken`.

## How the facets connect

Claims link across facets through typed `ael.ref` handles:

- A `Requirement` is met by `Component`s, `Operation`s, and `Flow`s via `satisfies`.
- A `Decision` governs `Component`s and explains `Forbid` edges through `per = [ref.decision("...")]`.
- An `Invariant` is preserved by architectural or behavioral entities and anchored to test evidence through `impl.Bind`.

`ael check` validates every cross-facet reference statically; a claim referencing a missing entity fails with `spec/unresolved-ref`.

## Beyond the core ontology

- **`ael.impl`:** Binds entities to code and tests (`impl.Bind`, `impl.glob`, `impl.symbol`, `impl.file`, `impl.label`, `impl.Gap`).
- **`ael.change`:** Records active migrations and scoped waivers (`change.Change`, `change.Waiver`).
- **Domain packs:** Opt-in packages declared in `.ael/kcl.mod`, such as `packs.security` (`security.Label` for trust-boundary and taint checks).
- **Repo-local extensions:** Custom subclasses and compile-time `check:` rules in `.ael/ext/*.k`. See `ael doc authoring` and `ael doc schema`.
