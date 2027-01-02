<!--
Editor notes — how to write in this file (invisible when rendered):

- Format: Keep a Changelog + Semantic Versioning. Newest release first;
  work in progress under [Unreleased] at the top. On release, rename
  [Unreleased] to [<version>] - <date>, leave an empty [Unreleased] above
  it, and update the compare links at the bottom. The version must match
  Cargo.toml's workspace version (the release workflow rejects a mismatch).
- User-facing: say what changed for the reader — what they can now do, or
  what now works — not how it was built. Name the command or surface
  (ael check, ael diff, the Workbench) when it helps; leave out crate and
  library names, type refactors, and layout internals, unless the point
  is the visible effect (e.g. "starts faster").
- Concise: one bullet per change, one or two lines. Fold related commits
  and PRs into a single entry. Omit internal churn (test refactors, CI
  upkeep, docs wording) unless it changes what users can do. Group broad releases by user-facing
  area with plain bullets. For breaking releases, put one copyable prompt
  for coding agents immediately below the release heading.
  Follow the release skill for tone and examples.
- Linked: link the PR an entry comes from; where there is no PR, link the
  commit instead (short hash as link text). Link issues fixed.
- Lead each entry with what changed for the reader. Thank contributors and
  reporters at the end of the release, linking their names and work.
  Verify the reporter from the issue itself.
-->

# Changelog

Notable changes to AEL, following [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Experimental Elixir language support (`.ex`, `.exs`) behind
  `experimental = ["lang:elixir"]` in `.ael/kcl.mod`: extracts modules,
  protocols, implementations, functions, macros, guards, delegates, types, and
  ExUnit test entries, and resolves lexical aliases, module references, and
  `mix.exs` projects and dependencies. Contributed by `@towry`
  ([#151](https://github.com/0xff-ai/ael/pull/151)).
- Invariants can state when they hold. Declare the settings that
  matter by extending `ael.Regime` in `.ael/ext/`, then list the combinations in
  `holds_in`; any one is enough. `ael inspect`, `ael contract`, `ael map`,
  `ael vet` and the Workbench show the condition with the statement.
- `ael diff` reports a guarantee that now holds in fewer regimes as breaking, and
  one that holds in more as a change.
- `ael check` warns about a regime field that no `holds_in` uses
  (`lint/unused-regime-field`).
- `ael diff --fail-on=review-required` exits 1 on verifier re-pins and every
  other change that needs review, so CI can block them. `--fail-on=breaking` is
  the new spelling of `--fail-on-breaking`, which still works
  ([#109](https://github.com/0xff-ai/ael/issues/109)).
- `ael export <DIR>` writes the Workbench as a static site for any file host:
  the page plus one `workbench.jsonl` with the whole workspace. The text of
  project files stays out unless you pass `--source`. `--data-only` writes just the data file.
- When a pinned signature changes, `ael check` and `ael diff` quote the old and
  new declarations in every language, and name the changed members of a Rust
  trait. The old one comes from the base revision, `HEAD` by default. `ael diff --json`
  reports both as `signature` on repinned signatures
  ([#184](https://github.com/0xff-ai/ael/issues/184)).
- Nightly builds of `main` for every supported platform are on the
  [`nightly` prerelease](https://github.com/0xff-ai/ael/releases/tag/nightly). The
  README shows how to install one ([#320](https://github.com/0xff-ai/ael/pull/320)).

### Changed

- **Breaking:** Schema `check:` blocks now reject empty or whitespace-only strings across
  `Documented.{title,statement,description,rationale}`, `Entity.{id,subtype}`, `Ref.id`,
  `Interface.compatibility`, `Transition.condition`, `Operation.{pre,post,errors}`,
  `Decision.{rationale,rejected_alternatives}`, `Tradeoff.rationale`,
  `TradeoffSide.explanation`, `Assumption.if_broken`, `Waiver.{rule,reason}`,
  `Change.{_id,base,rationale}`, and `impl.{Glob,Symbol,File,Package}` targets and `purpose`.
- **Breaking:** `Tradeoff.via` renames to `Tradeoff.through` (`EdgeRel::Through`, JSON
  field `"through"`, CLI `through:` / `**Through:**`, Workbench `Through` label).
  `Transition.via` stays `via`.
- **Breaking:** `Invariant` drops the `category` field and `InvariantCategory` leaves the
  ontology. `lint/unverified-invariant` now checks every `Invariant` that lacks both
  `verifiers` and `gaps` in `impl.Bind`, and `security.Bind.sanitizes` accepts any in-scope
  `Invariant`. `MapRule` and `ScopedRuleDto` drop `category`, and `ael inspect` omits the
  `[category: ...]` tag.
- **Breaking:** Seven reference fields narrow from bare `[Ref]` to exact reference unions:
  `Invariant.scope`, `Decision.affects`, and `Tradeoff.via` accept only architecture and
  behavior references (`ComponentRef`, `ExternRef`, `InterfaceRef`, `StateRef`,
  `OperationRef`, `FlowRef`); `Decision.motivated_by` accepts `RequirementRef`,
  `InvariantRef`, and `TradeoffRef`; `Flow.recovers` accepts `StateRef` and `ComponentRef`;
  `Change.motivated_by` accepts `RequirementRef`, `InvariantRef`, `DecisionRef`,
  `TradeoffRef`, and `AssumptionRef`; `Change.deprecates` accepts `ComponentRef`,
  `ExternRef`, `InterfaceRef`, `StateRef`, and `OperationRef`. `Step.run` drops
  `ComponentRef` and accepts `OperationRef`, `FlowRef`, or `ExternRef`. `State.derived_from`
  now takes a non-empty list `[StateRef | ExternRef]` instead of a single `StateRef`.
- **Breaking:** `ael.Extern` now has its own entity kind `extern` with keys `extern.<id>`,
  instead of sharing `component.<id>` with `ael.Component`. `Component` drops the `external`
  field, and `Component` and `Extern` keep independent per-kind IDs. JSON reports emit
  `"kind": "extern"` and body tag `"Extern"`, CLI output qualifies extern references as
  `extern.<id>`, and `spec/unresolved-ref` hints when `ref.Component` and `ref.Extern` cross.
- Everything AEL keeps outside repositories is now in one directory:
  `~/.local/state/ael`, or `%LOCALAPPDATA%\ael` on Windows. `XDG_STATE_HOME` changes
  it, and `ael doctor` shows it. AEL deletes compiled specs and daemon directories
  unused for a week, and hook sessions idle for a month. It no longer reads
  `~/.cache/ael`, `$XDG_RUNTIME_DIR/ael` or `ael-<uid>` in the temporary directory; you can
  delete them once no older AEL is running. AEL also no longer creates `~/.kcl`
  ([#318](https://github.com/0xff-ai/ael/pull/318)).
- A daemon starts again after a crash even if another process has reused its
  process ID, and commands no longer wait five seconds for a daemon that fails to start
  ([#318](https://github.com/0xff-ai/ael/pull/318)).
- Compiled specs are cached on Windows too. `AEL_NO_CACHE` no longer has an effect
  ([#316](https://github.com/0xff-ai/ael/pull/316)).
- **Breaking:** `.ael/` files can no longer import KCL's `net` package, whose results depend
  on the network. `ael check` also reports an import of a directory or dependency
  that has the name of a KCL built-in, such as `datetime`, and never reads packages
  from your KCL vendor directory ([#316](https://github.com/0xff-ai/ael/pull/316)).
- Source builds now produce a CLI without the Workbench by default. Run
  `mise run build` to embed the current Workbench. Release binaries still include it
  ([#315](https://github.com/0xff-ai/ael/pull/315)).
- **Breaking:** the bindings of an entity move into the entity, as one list `binds`
  with one `Bind` per pack: `binds = [impl.Bind {code = [impl.Symbol("auth::verify")]}]`.
  Standalone `impl.Bind(ref.Component("gateway")) {...}` blocks no longer compile,
  and `security.Bind` in the same list replaces `security.Label`. The fields of both
  stay the same. Move each block into the entity it names and drop the reference.
  Join several blocks of one entity into one, because a second `Bind` of a pack is
  an error. `ael check` rejects a leftover block at its line, and points to the
  anchor or the `Bind` in every finding about one. A field that the kind of entity
  cannot have, such as `gaps` on a component, is now `spec/invalid-bind` instead of
  `spec/schema`. `ael diff` cannot compare against a revision that still uses the
  old blocks.
- **Breaking:** `triggered_by` on `ael.Flow` replaces `trigger` and `watches`. It
  lists the operations, states and externs that start the flow, each with an
  optional `condition`:
  `triggered_by = [ref.State("wal", condition = "It exceeds 1,000 frames.")]`. It
  accepts no text: describe a timer or a person in `statement`. JSON reports use
  `triggered_by` for the field and for the relation.
- **Breaking:** every entry of `Flow.steps` is an `ael.Step`. It has `run`, the operation,
  flow, component or extern that the step runs, `action`, a description, or both:
  `ael.Step {run = ref.Operation("append"), action = "Adds the entry."}` replaces
  `ael.Step(ref.Operation("append")) {action = "Adds the entry."}`,
  `ael.Step {run = ref.Operation("append")}` replaces a bare reference, and
  `ael.Step {action = "Adds the entry."}` replaces a text. A step that only has an
  `action` can now have `on_error`. `ael check` rejects each old step at its line and
  shows the new form. JSON reports write every step as an object with these fields.
- **Breaking:** `ael check` reports an operation in `Transition.via` that does not list the
  state in its `writes` (`arch/undeclared-write`). Until now such an operation could
  change a state that belongs to another component without an error from
  `arch/state-access`. Add the state to `writes`.
- **Breaking:** AEL uses one word, ID, for what identifies an entity or a rule. The argument
  of a declaration is called `_id`, and that of a `ref` function `id` (`_name` and `name`
  for a phase). Positional arguments such as `ref.Component("wal")` work as before, and
  `ael check` rejects the old keyword at its line. Rules in `ael doc rules --json` have an `id`.
- **Breaking:** an `ael.Operation` or `ael.State` has its own ID and names its
  component in the new required field `owner`:
  `ael.Operation("append") {owner = ref.Component("wal"), ...}` replaces
  `ael.Operation(ref.component("wal"), "append")`, and `ref.Operation("append")` and
  `ref.State("wal_file")` replace `ref.component("wal").operation("append")` and
  `ref.component("wal").state("wal_file")`. The entity is `operation.append` instead
  of `operation.wal::append`, so its name must be unique among the operations of
  the whole spec. `ael check` rejects the old notation at its line and reports a
  duplicate name with both locations. An extension of either kind takes
  `[_id: str]` and sets `id = _id`. Run `ael pin` after the change: it renames the entries
  of `.ael/ael.pins`, keeps their hashes, and lists any that differ. Until
  then `ael check` warns that it does not compare the old entries with the code.
  `ael history` follows an entity across the change. Moving an operation to another component
  no longer changes its ID, and `ael diff` lists it as a breaking change of `owner`.
  JSON reports use `owner` for the field and the relation, and operations in
  `ael contract` and added or removed entities in `ael diff` name it too. `ael diff`
  cannot compare against a revision with the old notation.
- **Breaking:** a reference is spelled like the declaration it refers to, with `ael`
  replaced by `ref`: `ref.Component("wal")` for `ael.Component("wal")`,
  `ref.Decision("log_first")`, `ref.Phase("open")`. The lowercase constructors, such
  as `ref.component`, are gone, and `ael check` reports each leftover at its line.
  `ref.Extern("etcd")` is new and refers to `ael.Extern("etcd")`. It takes the same
  `purpose`, `per` and `reason` as `ref.Component`. `ael check` rejects
  `ref.Component` for an extern and `ref.Extern` for a component, and names the one
  to write. An extern can no longer be the `parent` of a component or own an
  operation or a state. IDs, JSON reports, URLs and pins do not change:
  `component.etcd` stays. `ael diff` cannot compare against a revision that still
  uses the lowercase constructors.
- **Breaking:** the anchors of `ael.impl` are written like every other declaration:
  `impl.Symbol("wal::append")`, `impl.Glob`, `impl.File` and
  `impl.Package`. The name, pattern or path is the only argument, and a purpose
  goes in the block: `impl.File("Cargo.toml") {purpose = "Pins the format version."}`.
  The functions `impl.symbol`, `impl.glob`, `impl.file` and
  `impl.package` are gone, and `ael check` reports each leftover at its line. An
  empty `purpose`, which used to be dropped, is now an error. `ael check` reports an
  empty name at the line of the anchor instead of line 1. JSON reports do not
  change, but `ael diff` cannot compare against a revision that still uses the
  functions.
- **Breaking:** the phases of an `ael.State` are declarations, and transitions refer
  to them: `phases = [ael.Phase("open"), ael.Phase("sealed")]` and
  `ael.Transition {from = ref.Phase("open"), to = ref.Phase("sealed"), ...}`. Plain
  strings no longer compile. A phase can have a `statement` that says what is
  allowed or guaranteed in it, which `ael inspect` and the Workbench show and
  `ael diff` lists for review when it is reworded. `ael check` now rejects a
  duplicate phase, and reports an undeclared one at the line of the transition with
  the phases the state declares. In JSON reports, a phase is an object with a
  `name` and an optional `statement`, and `from` and `to` are objects with a `name`.
  `ael diff` cannot compare against a revision that still uses strings.
- **Breaking:** every `ael.State` needs a `guarantees` block that says what a
  reader can count on: `durability` (what survives a failure), `isolation` (what
  a reader sees while someone else accesses the data) and, only with
  `derived_from`, `freshness` (how far behind its source a copy can be). It
  replaces `form`, `persistence`, `concurrency`, `consistency` and `invalidation`,
  which no longer compile. Move a mechanism worth keeping to `description`, and
  write ordering or retention as an `Invariant` that the state `preserves`. See
  "What a state guarantees" in `ael doc authoring`. `ael inspect` and
  the Workbench show the answers. `ael diff` lists a reworded answer for review
  and cannot compare against a revision that still uses the removed fields.
- **Breaking:** `exposed_on` replaces `interface` on `ael.Operation` and names the
  interface through which callers reach the operation:
  `exposed_on = ref.Interface("command_line")`. Rename the field. Its type and every
  rule stay the same, and `ael check` rejects a leftover `interface` at its line.
  JSON reports use `exposed_on` for the field and the relation, and an interface
  "exposes" its operations in `ael inspect` and the Workbench. `ael diff` cannot
  compare against a revision that still sets `interface`
  ([#254](https://github.com/0xff-ai/ael/issues/254)).
- `ael diff --json` names the edited `field` of each contract text change, and the
  text output shows it.
- **Breaking:** `ael map` answers the task at hand instead of printing the whole
  spec. `ael map write busy lock timeout` ranks entities of every kind by those
  words and prints up to ten, each with its statement and the code bound to it. It
  takes keywords, not a question: a keyword that matches nothing is reported and
  costs nothing. `ael map wal`, with the ID of a component, prints its files, what
  it uses, what uses it, what it must not import, and the IDs of its flows,
  invariants and decisions. Without arguments it prints a few lines: what the
  system is, its top-level components and how to search.
- `ael map --json` without keywords still prints the whole map. It lists the ID of
  every requirement, decision and flow instead of the first 12 of each, without an
  `omitted` count. `ael map <keyword>... --json` prints the matches, and no longer
  a filtered map with `query` and `matched_entities`.
- The agent hooks and skills point to `ael contract <file>` for a known file and to
  a keyword search otherwise.
- **Breaking:** `ael.Extern("etcd")` declares a dependency outside the repository
  and replaces `external = True` on `ael.Component`, which no longer compiles. It
  accepts `implements` besides the shared entity fields. Refer to
  it with `ref.Extern("etcd")`. `ael diff` refuses a base revision that still uses
  `external = True`.
- A `forbids` entry can name a requirement as the reason for a boundary, besides
  an invariant or a decision.
- An `impl.Symbol` of an operation, state, interface or flow now also finds code
  in files that another component owns: `ael check` looks in the component's own
  files first, and in all production code when nothing matches there. Ownership
  and boundaries do not change, and `ael inspect` names the owner next to the
  location.
- `ael check` and `ael scan --anchors` suggest the shortest name that is unique,
  such as `impl.Symbol("wal::init")`. This now works in C too. For an ambiguous
  name, `ael check` lists each candidate with its longer name and location, and
  no longer presents the first one as the fix.
- `ael diff` lists added verification gaps and waivers that need review, and no
  longer reports a diff with only those as having no breaking changes
  ([#109](https://github.com/0xff-ai/ael/issues/109)).

### Removed

- **Breaking:** `mode` on `ael.Flow` and `FlowMode` are gone. Delete it. The
  check that `recovery` requires `recovers` is gone; `recovers` stays optional.
- **Breaking:** `impl.label`, `@ael-label` comments, label pins and the rule
  `drift/label-modified` are gone. Bind a test that fails without the marked
  code. To keep a hash of the code itself, list its function in `verifiers`.
- **Breaking:** `status` on `ael.Assumption`, `AssumptionStatus` and the rule
  `lint/challenged-assumption` are gone. Delete the field, and list the assumption
  in `motivated_by` of a `Change`.
- **Breaking:** `delivery` on `ael.Interface` is gone. Delete it and write an
  `ael.Invariant` that the interface lists in `preserves`.
- **Breaking:** `runtime` on `ael.Component` and `ael.Extern` is gone. Delete
  it; a rule about where code runs is an `ael.Invariant`.
- **Breaking:** `effects` on operations and flows, `ael.EffectSpec` and the rule
  `arch/forbidden-effect` are gone. Delete the field, and write an `ael.Invariant`
  with a test where an operation or flow must not block. `ael check` rejects a
  leftover `effects` at its line, and JSON reports no longer include `effects`,
  `forbidden_effects` or `direct_effects`.
- **Breaking:** `ael.Use` and `consumes` on `ael.Component` are gone, and `uses`
  takes over both. It lists components and interfaces, each with an optional
  `purpose`: `ref.Extern("etcd", purpose = "Stores cluster objects.")` or
  `ref.Interface("cni", purpose = "Configures pod networking.")`. Move the
  entries of `consumes` and `via` to `uses`, and drop `parts`. `ael check`
  rejects leftovers at their line and `purpose` outside `uses`, but no longer
  checks that the used component implements the interface. An interface in `uses`
  does not permit an import of the component that implements it. In JSON reports,
  an entry is the reference itself with `purpose` beside its `id`, and the
  `consumes` and `uses_part` relations are gone. `ael diff` cannot compare
  against a revision that still declares either.
- **Breaking:** `visibility` on `ael.Component`, with the `arch/visibility` rule.
  AEL checked it only between declarations in the spec, never against imports.
  Delete the field and any waiver of the rule. `ael check` rejects a leftover
  `visibility` at its line, and `ael diff` cannot compare against a revision that
  still sets it. `parent` stays, and children still inherit its `forbids`.
  Nothing protects a formerly internal component by default: a new component can
  use it until you forbid that, in the component or in a parent it shares with
  others. Unlike `visibility`, `forbids` is also checked against imports:
  `forbids = [ref.Extern("etcd", reason = "Only the API server talks to etcd.")]`.
- **Breaking:** a symbol anchor no longer takes a `file`. Delete the argument, and
  add the qualifiers that `ael check` lists if it then reports an ambiguity.
  `ael check` rejects a leftover `file` at its line. When no name is unique,
  such as for the same function in `view.ts` and `view.tsx`, bind `impl.File`.
  JSON reports name the symbol without `file#`. The Workbench
  in the browser locates symbols from `.ael/ael.pins`, so it leaves out unpinned
  ones. `ael diff` cannot compare against a revision that still passes a `file`.
- **Breaking:** `ael.Forbid` is gone. `forbids` is a list of references, and
  the explanation is an argument: `ref.Component("api", per = ref.Decision("log_first"))`
  or `ref.Component("ui", reason = "...")`. `per` takes one reference, not a
  list. `ael check` reports either argument outside `forbids`. In JSON reports,
  a `forbids` entry is the reference itself with `per` and `reason` beside its
  `id`, and `per` is one value. `ael diff` cannot compare against a revision
  that still declares a `Forbid`.
- **Breaking:** `allow_explicit_type_only_imports` is gone, and one rule replaces
  it. `forbids` covers dependencies that exist when the program runs, so
  `import type`, `export type` and `import("x").T` in TypeScript never count, as
  imports under `if TYPE_CHECKING:` in Python already did not. A spec can no
  longer forbid a type-only import; give shared types their own component
  instead. An inline `import { type T }` can still load its module, so it now
  counts for external packages as it does for files in the repository. Write
  `import type { T }` to avoid the finding. `ael vet` no longer lists an
  undeclared edge that has only type-only imports.
- **Breaking:** the `Config` kind, `ConfigGate` and the `when` gates on
  constraints, invariants, operations and flows are gone, along with
  `spec/config-gate` and `vet/unconditioned-config-ref`. State the condition
  with `holds_in` on the guarantee, drop gates on operations and flows, and
  delete `config.*` entries from `.ael/ael.pins` before running `ael pin`.
  `ael diff` cannot compare against a revision that still declares a `Config`.
- **Breaking:** `ael.Measure`, `ael.Bound`, `ref.measure`, the `bounds` field of
  requirements, constraints and invariants, and `measures` on tradeoff sides,
  with the `lint/unverified-measure` rule. Write the limit in the `statement`,
  such as "completes within 400 ms at p99 under peak load", and bind the
  benchmark to that entity. Delete `measure.*` entries from `.ael/ael.pins`
  before running `ael pin`. `ael diff` cannot compare against a revision that
  still declares a `Measure` or a `Bound`, lists a changed limit as reworded text
  for review, and no longer reports a loosened one as breaking.
- **Breaking:** `ael.Constraint`, `ref.constraint` and the constraint categories
  are gone, along with the constraint sections of `ael map`, `ael contract` and
  the Workbench. Make a property that one state or step of the running system
  could break an `ael.Invariant`, with an entity that `preserves` it. Make
  anything else that is imposed an `ael.Requirement`, with an entity that
  `satisfies` it. Move a fact about an external system to its `statement`.
  `ael diff` cannot compare against a revision that still declares a
  `Constraint`, and a forbidden import that cites no rule in `per` no
  longer names a decision.

### Fixed

- KCL schema diagnostics now append migration hints for removed field, schema, and
  constructor names (replacing fuzzy KCL guesses on matches), and `spec/invalid-bind`
  rejects top-level variables that define a `Bind` without reaching any entity's `binds`.
- `ael diff` now compares `ael.System` and `ael.Term` context declarations (reporting
  additions, amendments, and removals under `context_changes` and in Markdown output),
  routes `Extern.statement` and `Interface.statement` rewordings to review-required
  `contract_text_changes`, and corrects the `impl.Bind.verifiers` docstring to match
  `[ael] ignore`.
- Python boundaries now cover `importlib.import_module("…")` and
  `__import__("…")` calls with a literal module name
  ([#152](https://github.com/0xff-ai/ael/issues/152)).
- `ael history` exits 2 instead of 4 when every requested target is unknown;
  a batch with any match or another kind of item error still exits 4
  ([#110](https://github.com/0xff-ai/ael/issues/110)).
- `impl.file()` verifiers written with CRLF line endings no longer fail the
  `git-pre-commit` hook on Windows. If you pinned CRLF files, run `ael pin` once
  ([#159](https://github.com/0xff-ai/ael/issues/159)).
- `ael vet` no longer lists a declared `uses` edge under "Neutral one-way
  edges" when imports confirm it; the edge stays an agreement
  ([#110](https://github.com/0xff-ai/ael/issues/110)).
- `ael scan --jsonl` now keeps only the rows of the selected `--section`,
  `--symbols` or `--tests`, instead of always printing everything
  ([#107](https://github.com/0xff-ai/ael/issues/107)).
- A Python standard library import such as `import io` no longer gets a
  `source_roots` warning when a first-party module shares its name
  ([#210](https://github.com/0xff-ai/ael/issues/210)).
- `ael check` reports a reference to an entity that does not exist at the line of
  the reference, not at the start of the declaration. Errors in a `change.Change`
  point to the reference, the waiver or the Change, instead of line 1 of the file.
- `ael check` and `ael pin` accept a pin file with entries for a kind of entity
  that AEL no longer has, such as `constraint.wal_only`. `ael check` warns about them and
  `ael pin` removes and lists them. Before, both stopped with an error, and the
  entries had to be deleted by hand.

## [0.3.0] - 2026-12-16

```text
Migrate this repository from AEL 0.2.0 to 0.3.0. Check scripts, CI, agent
instructions, integrations, and the spec. Apply only changes that affect us.
Ask a human reviewer before editing .ael/, running ael pin, or changing who
can approve spec edits. Never add spec-acceptance bypasses to coding-agent
instructions.

Rename .ael/ael.lock to .ael/ael.pins with `git mv .ael/ael.lock .ael/ael.pins`
(do not run `ael pin` first), and replace `ael lock` with `ael pin`. Replace
`ael reconcile` and `ael check --depth` with `ael vet`, `ael check --only-new`
with `ael check --incremental`, `ael schema` with `ael dev json-schema`,
and `ael setup --yes` with `ael setup --non-interactive`. Drop `--mode` and
its value from `ael setup` calls: setup now initializes `.ael/` when missing
and leaves the first spec to your coding agent. Replace
`ael setup --mode skip` with `ael skill install`. Refresh installed agent
skills with `ael skill install`.

Update rule IDs in CI filters, SARIF consumers, scripts, and waivers: replace
`drift/needs-lock` with `pin/needs-update`, `drift/invariant-changed` with
`verify/rerun-required`, `model/readonly-spec` with `spec/readonly`, and all
other `model/*` rules (`config-gate`, `duplicate-id`, `import-isolation`,
`invalid-bind`, `invalid-dependency`, `invalid-waiver`, `schema`,
`unresolved-ref`) with `spec/*`. Handle the new `pin/invalid` rule (unmigrated
`.ael/ael.lock` or corrupt `.ael/ael.pins`), and remove references to
`lint/external-aliases-without-packages`.

In human-reviewed CI scripts that compare pull requests against a protected
base branch, replace `ael check --yes` with `ael check --allow-spec-edit`. For
git pre-commit acceptance, replace `git -c ael.architect=true` with
`git -c ael.allowSpecEdit=true`. For Claude Code hook invocations, replace
`AEL_ARCHITECT` with `AEL_ALLOW_SPEC_EDIT` (standalone `ael check` ignores
this variable).

Remove entity aliases and rename `security.Bind` to `security.Label` in `.ael/`.
Put each entity's promise or boundary in `statement` and move implementation
mechanisms to `description`. Replace `--max-tokens`, HTTP `max_tokens`, and
Rust `TokenBudget` with `full` or `essential` scope (pass `--full` to
`ael inspect` when a script expects the 2-hop neighborhood). Update edit
contract JSON readers for `ownership`, `operations[id]`, anchor `purposes[id]`,
and `pin_state` (removing `owners[].purpose`); map JSON readers for `facets`
and `pin_status` (removing `invariants`, `forbidden_effects`, and
`lock_status`); inspect JSON readers (removing `budget`, `truncated`,
`omitted`, `estimated_tokens`, and `hard_clamped`, and renaming
`resolved_anchors[].locked` to `pinned`); check JSON readers for `phases`;
context JSON readers for `pinned`; and diff JSON readers for
`pinned_changes`. Adapt Rust callers to typed `ael-engine` reports.

Run affected tests and `ael check`. Summarize the changes, any findings, and
any spec or pin updates awaiting human approval.
```

### Writing and reviewing specs

- `ael pin` and `.ael/ael.pins` replace `ael lock` and `.ael/ael.lock` for
  recording anchored signatures, bound tests, and `@ael-label` sections,
  avoiding confusion with auto-regenerated package lockfiles ([#103](https://github.com/0xff-ai/ael/pull/103)).
- `ael check` rejects unmigrated lockfiles and corrupt pins. `ael pin` refuses
  to overwrite the baseline ([#127](https://github.com/0xff-ai/ael/pull/127)).
- `ael inspect` labels entity kinds, relationship direction and state transitions.
  `ael history` shows each tradeoff once, and `ael vet` separates tables from surrounding text ([#133](https://github.com/0xff-ai/ael/pull/133), [#134](https://github.com/0xff-ai/ael/pull/134)).
- `ael vet` compares your spec with imports and files that often change
  together, and flags invariants without verifiers or bindings where a whole
  file is the only evidence ([#62](https://github.com/0xff-ai/ael/pull/62), [#66](https://github.com/0xff-ai/ael/pull/66)).
- `ael vet` no longer flags whole-file tests in languages AEL cannot parse
  when every binding explains its purpose. Review them with `ael vet --section evidence` ([#104](https://github.com/0xff-ai/ael/issues/104), [#111](https://github.com/0xff-ai/ael/pull/111)).
- Record what is still untested and why with `impl.Gap`. Declared gaps appear
  alongside verifiers in `ael contract`, `ael vet`, `ael inspect`, and the
  Workbench ([#66](https://github.com/0xff-ai/ael/pull/66)).
- `ael history` follows unambiguous renames through Git, so you no longer need
  to keep old entity aliases in `.ael/` ([#61](https://github.com/0xff-ai/ael/pull/61)).
- An empty `.ael/` directory, or one with only its scaffold, now reports a
  missing spec cleanly instead of exiting with an internal error ([#90](https://github.com/0xff-ai/ael/pull/90), [#103](https://github.com/0xff-ai/ael/pull/103)).

### Checks and pull requests

- Architecture checks do less work when refreshing TypeScript imports and
  component boundaries ([#98](https://github.com/0xff-ai/ael/issues/98), [#100](https://github.com/0xff-ai/ael/pull/100)).

- `ael check --incremental --base main` reports only new findings while still
  failing closed when spec errors block code verification ([#62](https://github.com/0xff-ai/ael/pull/62), [#103](https://github.com/0xff-ai/ael/pull/103)).
- `ael diff --fail-on-breaking` catches removal of the last verifier for an
  obligation, even when you declare a gap in its place ([#66](https://github.com/0xff-ai/ael/pull/66)).
- Pull request comments now summarize changes to contracts, pinned verifiers,
  gaps, and waivers, staying quiet on routine code changes ([#68](https://github.com/0xff-ai/ael/pull/68)).

### Working with coding agents

- AEL ships four focused skills: `ael-understand`, `ael-init`, `ael-edit`, and
  `ael-code`. Manage them with `ael skill` ([#46](https://github.com/0xff-ai/ael/pull/46), [#56](https://github.com/0xff-ai/ael/pull/56), [#103](https://github.com/0xff-ai/ael/pull/103)).
- `ael setup` no longer takes `--mode`. It initializes `.ael/` when it is
  missing, leaves an existing `.ael/` untouched, installs the agent skills,
  and hands off to your coding agent to write the first spec; it no longer
  writes `.ael/system.k`. To install only the skills, run
  `ael skill install`. Passing `--mode` prints a migration hint ([#127](https://github.com/0xff-ai/ael/pull/127)).
- `ael setup` lets you choose where to install skills and prints a copyable
  prompt for each skill ([#131](https://github.com/0xff-ai/ael/pull/131), [#132](https://github.com/0xff-ai/ael/pull/132)).
- `ael-init` now prompts agents to check whether low-level components should
  forbid higher-level dependencies and whether hot paths should forbid blocking or I/O ([#105](https://github.com/0xff-ai/ael/issues/105), [#106](https://github.com/0xff-ai/ael/issues/106), [#111](https://github.com/0xff-ai/ael/pull/111)).
- Pi coding agents can enforce AEL session maps and edit checks with
  `ael hook install pi`, which installs the bundled Pi extension directly
  without needing an npm package ([#33](https://github.com/0xff-ai/ael/pull/33),
  [edbab1c](https://github.com/0xff-ai/ael/commit/edbab1c910c204a75d45ad3e5fcd7a4caad26206)).
- CLI commands run from any subdirectory inside a Git worktree automatically
  locate the nearest `.ael/` workspace and resolve relative file arguments ([#103](https://github.com/0xff-ai/ael/pull/103)).
- `ael inspect <id>` prints a compact direct-relations summary by default;
  pass `--full` for the full two-hop neighborhood ([#57](https://github.com/0xff-ai/ael/pull/57), [#103](https://github.com/0xff-ai/ael/pull/103)).
- `ael contract <file>` separates file-local obligations from component
  boundaries and distinguishes unowned production files from tests and ignored
  paths ([#65](https://github.com/0xff-ai/ael/pull/65), [#103](https://github.com/0xff-ai/ael/pull/103)).
- All four [handbook guides](https://github.com/0xff-ai/ael/tree/v0.3.0/handbook/) are available offline through `ael doc` ([#55](https://github.com/0xff-ai/ael/pull/55)).

### Platforms and installation

- Native CLIs and per-worktree daemons now build, package, and run on Windows
  (`ael-x86_64-pc-windows-msvc.zip`), macOS, and Linux ([#45](https://github.com/0xff-ai/ael/issues/45),
  [#50](https://github.com/0xff-ai/ael/pull/50), [#93](https://github.com/0xff-ai/ael/pull/93),
  [#111](https://github.com/0xff-ai/ael/pull/111)).
- macOS release binaries are signed with an Apple Developer ID, notarized by
  Apple, and keep function symbols (`debuginfo` stripped)
  ([#114](https://github.com/0xff-ai/ael/pull/114)).
- Release archives, the `ael-wasm.wasm` WASI engine for the browser Workbench,
  and multi-arch container images (`ghcr.io/0xff-ai/ael` for linux/amd64 and
  linux/arm64, running non-root with `AEL_NO_DAEMON=1`) ship with GitHub
  build-provenance attestations verifiable with `gh attestation verify`
  ([c94009d](https://github.com/0xff-ai/ael/commit/c94009d3ec21f5ee3ab5424584dc6e5ba2952f52)).
- Stable releases publish a Homebrew formula alongside GitHub Release archives,
  container images, and the shell installer; npm publishing is now opt-in
  ([#94](https://github.com/0xff-ai/ael/pull/94),
  [c94009d](https://github.com/0xff-ai/ael/commit/c94009d3ec21f5ee3ab5424584dc6e5ba2952f52)).

### Language support

- TypeScript indexing recognizes functions defined with `Effect.fn`, wrapped
  callable exports, and registered test suites including `@effect/vitest` ([#38](https://github.com/0xff-ai/ael/pull/38), [#103](https://github.com/0xff-ai/ael/pull/103)).
- Go import resolution handles `/v2+` major-version module suffixes ([#103](https://github.com/0xff-ai/ael/pull/103)).
- Mixed-language repositories accept ownership globs for files AEL does not
  parse, such as Lean files in a Go project ([#31](https://github.com/0xff-ai/ael/pull/31)).

### Workbench and integrations

- Embed the Workbench in your own application and register custom tabs with
  `definePerspective` ([#29](https://github.com/0xff-ai/ael/pull/29)).
- The Workbench rejects truncated GitHub file trees instead of opening an
  incomplete repository ([#34](https://github.com/0xff-ai/ael/pull/34)).
- Edit contract JSON normalizes each operation once under `operations[id]` and
  records per-operation anchor purposes under `purposes[id]` ([#64](https://github.com/0xff-ai/ael/pull/64)).
- Rust callers of `ael-engine` receive typed report structs directly ([#59](https://github.com/0xff-ai/ael/pull/59)).

### Thanks

- [@SBoudrias](https://github.com/SBoudrias) reported slow architecture refreshes ([#98](https://github.com/0xff-ai/ael/issues/98)) and implemented the speedup ([#100](https://github.com/0xff-ai/ael/pull/100)).
- [@artile](https://github.com/artile) added Effect support for TypeScript ([#38](https://github.com/0xff-ai/ael/pull/38)).
- [@berkantay](https://github.com/berkantay) made agent skills readable from the CLI and verified the CLI test suite on macOS ([#46](https://github.com/0xff-ai/ael/pull/46), [#50](https://github.com/0xff-ai/ael/pull/50)).
- [@caioniehues](https://github.com/caioniehues) fixed empty `.ael/` workspace handling ([#90](https://github.com/0xff-ai/ael/pull/90)).
- [@justmatias](https://github.com/justmatias) requested native Windows npm distribution ([#45](https://github.com/0xff-ai/ael/issues/45)).
- [@tjm8874](https://github.com/tjm8874) reported the ownership mismatch in a Go and Lean repository ([#28](https://github.com/0xff-ai/ael/issues/28)).

## [0.2.0] - 2026-12-11

### Added

- Go and Python projects are now first-class: their imports, symbols, and
  tests are understood by `ael check` and `ael scan`
  ([#11](https://github.com/0xff-ai/ael/pull/11)).
- Repositories using SHA-256 Git hashes can be opened and checked like any
  other repository ([#22](https://github.com/0xff-ai/ael/pull/22)).
- `ael diff` warns you when a change weakens coverage — new `[ael] ignore`
  patterns or narrower `impl.owns` globs — instead of letting it pass
  silently ([#14](https://github.com/0xff-ai/ael/pull/14)).
- Release downloads now include `ael-wasm.wasm`, so the hosted Workbench
  runs the same compiler build as your CLI ([cf19e2e](https://github.com/0xff-ai/ael/commit/cf19e2e235624cf08da90563371f0573a70ea654)).
- The Workbench opens straight onto the System Map, the fastest way to get
  your bearings in a repository ([201f971](https://github.com/0xff-ai/ael/commit/201f9718a866a92ba76ae2380556eb32cddd74c8)).

### Changed

- CLI and Workbench now share one consistent model of your repository, so
  the map, reports, and checks agree with each other
  ([#15](https://github.com/0xff-ai/ael/pull/15)).
- The Workbench starts faster and draws the System Map sooner
  ([048547a](https://github.com/0xff-ai/ael/commit/048547a289bd51fa956267ead20c9cd92b95477a),
  [86c0f74](https://github.com/0xff-ai/ael/commit/86c0f74581d06d8ad4ff9c87ca65ff9c9744daa7)).

### Fixed

- In TypeScript monorepos, imports between your own packages now resolve
  even before dependencies are installed
  ([#14](https://github.com/0xff-ai/ael/pull/14)).
- Workbench maps now show cyclic and self-referencing components correctly
  instead of dropping or clipping them
  ([#18](https://github.com/0xff-ai/ael/pull/18)).

### Thanks

- [@Nitewriter](https://github.com/Nitewriter) reported [#12](https://github.com/0xff-ai/ael/issues/12) and [#13](https://github.com/0xff-ai/ael/issues/13).
- [@ikyyyhashmap](https://github.com/ikyyyhashmap) reported [#20](https://github.com/0xff-ai/ael/issues/20).

## [0.1.0] - 2026-12-10

### Added

- First release of AEL: check that your code still matches your
  repository's intent, architecture, behaviour, and reasoning, and browse
  it all in the Workbench.

[Unreleased]: https://github.com/0xff-ai/ael/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/0xff-ai/ael/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/0xff-ai/ael/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/0xff-ai/ael/compare/v0.1.0-rc.1...v0.1.0
