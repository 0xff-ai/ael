"""Architecture Facet — Boundaries and state (`Use`, `Forbid`, `Component`, `Interface`, `State`, `Transition`).

Models static subsystems, permitted/forbidden dependency boundaries, interfaces, and shared/durable state.
Attach file globs, symbol anchors, and security tiers separately via `impl.Bind` and `security.Bind`.
"""

# Component encapsulation boundary (`public` or `internal` to `parent` subtree).
type Visibility = "public" | "internal"

# Interface boundary form (`api`, `wire`, `format`, `plugin`, or `stream`).
type Mechanism = "api" | "wire" | "format" | "plugin" | "stream"

# Structural archetype of a `State` (`cache` requires `invalidation`).
type StateForm = "store" | "log" | "stream" | "cache" | "model" | "ir" | "pool"

# Durability tier of a `State` (`memory`, `disk`, `replicated`, or `kernel`).
type Persistence = "memory" | "disk" | "replicated" | "kernel"

# Cross-component `State` access policy (`arch/state-access`).
type StateAccess = "owner_only" | "shared_read" | "shared_write"

# Synchronization discipline protecting a `State`.
type ConcurrencyModel = "immutable" | "single_owner" | "append_only" | "mutex" | "rwlock" | "atomic" | "mvcc"

schema Use[comp: ComponentRef]:
    """Contextual `Component.uses` edge naming `purpose`, crossed `via` interfaces, or target-owned `parts`.

    Examples
    --------
    ```kcl
    ael.Use(ref.component("accounts")) {
        via = [ref.interface("balance_api")]
    }
    ```
    """
    target: ComponentRef = comp
    purpose?: str # Concise present-tense explanation of why the caller depends on `target`.
    via?: [InterfaceRef] # Name the interfaces this dependency actually crosses. The target or a child must implement them.
    parts?: [OperationRef | StateRef | ConfigRef] # Name additional target operations, state or settings. Put direct calls in `Operation.calls`. Both `ael contract` and `ael reconcile` show them.

    check:
        len(purpose.strip()) > 0 if purpose is not Undefined and purpose is not None, "Use purpose must be non-empty when set"
        (purpose and len(purpose.strip()) > 0) or (via and len(via) > 0) or (parts and len(parts) > 0), "Use must declare at least one of purpose, via, or parts"

schema Forbid[comp: ComponentRef]:
    """Contextual `Component.forbids` edge linking a forbidden dependency to governing `per` rules or a `reason`.

    Examples
    --------
    ```kcl
    ael.Forbid(ref.component("api")) {
        per = [ref.constraint("offline_import")]
    }
    ```
    """
    target: ComponentRef = comp
    per?: [ConstraintRef | InvariantRef | DecisionRef] # Link a shared rule here so each prohibition keeps the same rationale.
    reason?: str # Give a reason specific to this boundary. Omit it if `per` already explains the prohibition.

    check:
        len(reason.strip()) > 0 if reason is not Undefined and reason is not None, "Forbid reason must be non-empty when set"
        (reason and len(reason.strip()) > 0) or (per and len(per) > 0), "Forbid must declare at least one of per or reason"

schema Component[slug: str](Entity):
    """Bounded subsystem, crate, package, service, or external dependency.

    Bind repo files to internal components via `impl.Bind.owns`; set `external = True` for third-party deps outside this repo.
    """
    id = slug
    kind = "component"
    parent?: ComponentRef # Enclosing parent `Component` (parent needs no `impl.Bind.owns`); children inherit `forbids` and `internal` visibility shields this subtree from outside `parent`.
    external: bool = False # True for third-party deps/services outside this repo (must not have `impl.Bind.owns`).
    visibility: Visibility = "public" # `"public"` or `"internal"` (private to `parent`'s subtree, enforced by `arch/visibility`).
    runtime?: str # Execution environment or integration form (e.g. `"in_process_rust_crate"`, `"subprocess_cli"`).
    uses?: [ComponentRef | Use] # Permitted direct dependencies (bare `ComponentRef` or `ael.Use(...)`).
    forbids?: [ComponentRef | Forbid] # Prohibited dependencies enforced on spec edges and live source imports (`arch/forbidden-dep`).
    implements?: [InterfaceRef] # `Interface`s provided or served by this component.
    consumes?: [InterfaceRef] # `Interface`s called or consumed by this component.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this component.
    preserves?: [InvariantRef] # `Invariant`s actively upheld by this component.

schema Interface[slug: str](Entity):
    """Named boundary contract: API surface, wire protocol, durable format, plugin ABI, or stream."""
    id = slug
    kind = "interface"
    mechanism: Mechanism # Boundary form (`api`, `wire`, `format`, `plugin`, or `stream`); changes are breaking in `ael diff`.
    compatibility?: str # State which versions readers accept and what must keep working across upgrades. Keep each promise here once.
    delivery?: str # Transport or messaging guarantee (e.g. `"at-least-once"`, `"ordered per partition"`).
    preserves?: [InvariantRef] # `Invariant`s guaranteed across every call or message on this interface.

schema Transition:
    """Typed state-machine edge between two declared `State.phases`, triggered by authorized `Operation`s."""
    from: str # Origin phase name (must appear in `State.phases`).
    to: str # Destination phase name (must appear in `State.phases`).
    via: [OperationRef] # Non-empty list of `Operation`s authorized to perform this transition.
    condition?: str # Guard predicate or precondition required for the transition.

    check:
        len(via) > 0, "Every transition must reference at least one triggering Operation"

schema State[comp: ComponentRef, slug: str](Entity):
    """Component-owned durable store, WAL, cache, stream, in-memory model, IR, pool, or state machine."""
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    kind = "state"
    component: ComponentRef = comp
    form: StateForm # Archetype (`store`, `log`, `stream`, `cache`, `model`, `ir`, `pool`); `"cache"` requires `invalidation`.
    persistence: Persistence = "memory" # Durability tier (`memory`, `disk`, `replicated`, or `kernel`).
    access: StateAccess = "owner_only" # Cross-component access policy enforced by `arch/state-access`.
    concurrency?: ConcurrencyModel # Synchronization discipline protecting concurrent access.
    derived_from?: StateRef # Authoritative upstream `State` this cache, index, or projection derives from.
    invalidation?: str # Stale-entry invalidation/eviction policy (required when `form == "cache"`).
    consistency?: str # Consistency model exposed to readers (e.g. `"linearizable"`, `"snapshot"`).
    phases?: [str] # Ordered state-machine phase names (required when `transitions` is declared).
    transitions?: [Transition] # Legal phase transitions whose endpoints belong to `phases`.
    preserves?: [InvariantRef] # `Invariant`s upheld by this state's durability or transition rules.

    check:
        (invalidation and len(invalidation) > 0) if form == "cache", "Cache state must declare an invalidation policy"
        (phases and len(phases) > 0) if transitions, "States declaring transitions must declare phases"
        all t in transitions {
            t.from in phases and t.to in phases
        } if transitions and phases, "All transition endpoints must belong to declared phases"
