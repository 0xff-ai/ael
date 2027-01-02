"""Architecture Facet — Boundaries and state (`Component`, `Extern`, `Interface`, `State`, `Phase`, `Transition`).

Models static subsystems, permitted/forbidden dependency boundaries, interfaces, and shared/durable state.
Attach file globs, symbol anchors, and security tiers with `impl.Bind` and `security.Bind` in `binds`.
"""

# Interface boundary form (`api`, `wire`, `format`, `plugin`, or `stream`).
type Mechanism = "api" | "wire" | "format" | "plugin" | "stream"

# Cross-component `State` access policy (`arch/state-access`).
type StateAccess = "owner_only" | "shared_read" | "shared_write"

schema Component[_id: str](Entity):
    """Bounded subsystem, crate, package, or service that this repository owns.

    Bind repo files via `impl.Bind.code` globs. Declare a dependency outside this repository with `Extern`.

    `forbids` covers dependencies that exist when the program runs, for files in this repo and for external
    packages. An import that is certain to be erased never counts: TypeScript `import type` and `export type`
    declarations, TypeScript `import("x").T` types, and Python imports under `if TYPE_CHECKING:`. An inline
    `import { type T }` counts, because the module can still be loaded. When a type-only dependency across a
    boundary matters, give the shared types a component of their own that both sides use.

    A component may use any other that neither it nor an ancestor `forbids`. To reserve a component for some
    callers, add a `forbids` entry to the others or to a parent they share, and to each caller added later.

    `uses` takes components and interfaces. An `Interface` in `uses` records which contract this component
    depends on. It does not permit a call or an import into the component that implements the interface: that
    still needs the component itself in `uses`.

    Examples
    --------
    ```kcl
    ael.Component("storage") {
        title = "Storage"
        statement = "Persists entries in an append-only log."
        uses = [
            ref.Component("clock")
            ref.Interface("block_device", purpose = "Reads and writes log segments.")
        ]
        forbids = [
            ref.Extern("hyper")
            ref.Component("api", per = ref.Decision("log_first"))
            ref.Component("ui", reason = "The store must work without the HTTP layer.")
        ]
    }
    ```
    """
    id = _id
    kind: "component" = "component"
    parent?: ComponentRef # Enclosing parent `Component` (a parent need not claim code itself); children inherit `forbids`. Does not restrict who may use the children.
    uses?: [ComponentRef | ExternRef | InterfaceRef] # Direct dependencies: each `Component` or `Extern` this one may call or import, and each `Interface` it depends on. Say why with `ref.Component("x", purpose = "...")` or `ref.Interface("x", purpose = "...")`.
    forbids?: [ComponentRef | ExternRef] # Prohibited dependencies enforced on spec edges and live source imports (`arch/forbidden-dep`). Explain an entry with `ref.Component("x", per = ref.Decision("y"))` when the boundary follows from a recorded `Requirement`, `Invariant` or `Decision`, or with `reason = "..."` when only a local explanation exists.
    implements?: [InterfaceRef] # `Interface`s provided or served by this component.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this component.
    preserves?: [InvariantRef] # `Invariant`s actively upheld by this component.

schema Extern[_id: str](Entity):
    """Dependency outside this repository that the spec needs to name, not every third-party package.

    Declare one when another entity refers to it, for example in `uses`, `forbids`, or `scope`: a database, an OS kernel, or a library behind a boundary.
    Refer to it with `ref.Extern("<id>")`.
    Bind its packages via `impl.Package` entries in `impl.Bind.code`; it cannot claim repo files.

    Examples
    --------
    ```kcl
    ael.Extern("etcd") {
        title = "etcd"
        statement = "Stores every cluster object in a Raft-replicated key-value store."
    }
    ```
    """
    id = _id
    kind: "extern" = "extern"
    implements?: [InterfaceRef] # `Interface`s this dependency provides or serves.

schema Interface[_id: str](Entity):
    """Named boundary contract: API surface, wire protocol, durable format, plugin ABI, or stream."""
    id = _id
    kind: "interface" = "interface"
    mechanism: Mechanism # Boundary form (`api`, `wire`, `format`, `plugin`, or `stream`); changes are breaking in `ael diff`.
    compatibility?: str # Versioning, evolution, or deprecation contract (e.g. `"semver 1.x"`).
    preserves?: [InvariantRef] # `Invariant`s guaranteed across every call or message on this interface.

    check:
        len(compatibility.strip()) > 0 if not isnullish(compatibility), "Interface compatibility must be non-empty when set"

schema Phase[_name: str]:
    """Named phase of the state machine that a `State` goes through.

    A phase belongs to its `State` and is not an entity: it has no ID of its own. Transitions of the same
    `State` name it with `ref.Phase("<name>")`.

    Examples
    --------
    ```kcl
    ael.Phase("open")
    ael.Phase("sealed") {statement = "Accepts no more entries."}
    ```
    """
    name: str = _name # Name unique within the `State`.
    statement?: str # What is allowed or guaranteed while the state is in this phase. Set it when the name does not say so. Must be non-empty when set.

    check:
        name == _name if not isnullish(_name), "Phase name must equal `${_name}`, got `${name}`"
        len(statement.strip()) > 0 if not isnullish(statement), "Phase `${name}` has an empty statement: say what being in the phase means, or remove `statement`"

schema PhaseRef:
    """Ref to a `Phase` of the enclosing `State` (`ref.Phase`). It never names an entity, so it is not a `Ref`."""
    name: str # Name of the `Phase`.

schema Transition:
    """Typed state-machine edge between two declared `State.phases`, triggered by authorized `Operation`s."""
    from: PhaseRef # Origin phase (must be declared in `State.phases`).
    to: PhaseRef # Destination phase (must be declared in `State.phases`).
    via: [OperationRef] # Non-empty list of `Operation`s that make this transition. Each lists the state in its `writes` (`arch/undeclared-write`).
    condition?: str # Guard predicate or precondition required for the transition.

    check:
        len(via) > 0, "Every transition must reference at least one triggering Operation"
        len(condition.strip()) > 0 if not isnullish(condition), "Transition condition must be non-empty when set"

schema _StateGuarantees:
    """Block type of `State.guarantees`. Authors write a plain block and never name this schema.

    Every field is optional here because KCL reports a missing required field at this schema, not at the
    author's block. The checks on `State` require the fields and report the author's entity instead.
    """
    durability?: str # What survives when something fails? Name the failures that differ, such as a process crash and power loss. "None. Lost when the process exits." is a valid answer.
    isolation?: str # What can a reader see while someone else accesses the data? Describe what is visible, not the lock or thread that causes it.
    freshness?: str # How far behind its source can this copy be? Required with `derived_from`, and an error without it.

schema State[_id: str](Entity):
    """Data a component owns, such as a store, log, cache, stream, in-memory model or state machine, described by what a reader can count on.

    `guarantees` describes neither the shape of the data nor how it is built. Each field answers what a
    reader can count on after one kind of event: something fails (`durability`), someone else accesses the
    data at the same time (`isolation`), or the source of a copy changes (`freshness`). A new field needs a
    new kind of event.

    Durability and isolation are the D and I of ACID. Atomicity is a promise of an `Operation`, and
    consistency in the ACID sense is an `Invariant`. Ordering and retention are also an `Invariant`: list it
    in `preserves`. A mechanism worth recording goes in `description`.

    Examples
    --------
    ```kcl
    ael.State("balances") {
        owner = ref.Component("store")
        title = "Balances"
        statement = "Current balance per account."
        derived_from = [ref.State("log")]
        guarantees = {
            durability = "Lost on a crash and rebuilt from the log."
            isolation = "Readers see only complete updates."
            freshness = "Includes every acknowledged entry."
        }
    }
    ```
    """
    id = _id
    kind: "state" = "state"
    owner: ComponentRef # `Component` that holds the data. `access` does not restrict its own operations.
    access: StateAccess = "owner_only" # Cross-component access policy enforced by `arch/state-access`.
    derived_from?: [StateRef | ExternRef] # Authoritative upstream `State`s or `Extern`s this copy, cache, index or projection derives from. Non-empty when set; requires `guarantees.freshness`.
    guarantees: _StateGuarantees # What a reader can count on, one sentence or two per field.
    phases?: [Phase] # Ordered state-machine phases with unique names (required when `transitions` is declared).
    transitions?: [Transition] # Legal transitions. Their `from` and `to` name an entry of `phases` with `ref.Phase`.
    preserves?: [InvariantRef] # `Invariant`s this state upholds, such as its ordering, its retention, or a guarantee that has its own test.

    check:
        len((guarantees?.durability or "").strip()) > 0, "State must answer `guarantees.durability`: what survives when something fails?"
        len((guarantees?.isolation or "").strip()) > 0, "State must answer `guarantees.isolation`: what can a reader see while someone else accesses the data?"
        len(derived_from) > 0 if derived_from is not Undefined and derived_from is not None, "State derived_from must be non-empty when set"
        len((guarantees?.freshness or "").strip()) > 0 if derived_from, "State with `derived_from` must answer `guarantees.freshness`: how far behind its source can it be?"
        isnullish(guarantees?.freshness) if not derived_from, "`guarantees.freshness` is only for a copy: set `derived_from` to the source `State` or `Extern`, or remove `freshness`"
        (phases and len(phases) > 0) if transitions, "States declaring transitions must declare phases"
