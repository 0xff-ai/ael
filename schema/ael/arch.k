"""Architecture Facet — Boundaries and state (`Use`, `Forbid`, `Component`, `Interface`, `State`, `Transition`).

Models static subsystems, permitted/forbidden dependency boundaries, interfaces, and shared/durable state.
Attach file globs, symbol anchors, and security tiers separately via `impl.Bind` and `security.Label`.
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
    ael.Use(ref.component("rdb")) {
        purpose = "Streams full RDB snapshots on PSYNC2 fallback."
        via = [ref.interface("rdb_format")]
        parts = [ref.component("rdb").operation("bgsave_cmd")]
    }
    ```
    """
    target: ComponentRef = comp
    purpose?: str # Concise present-tense explanation of why the caller depends on `target`.
    via?: [InterfaceRef] # Interfaces implemented by `target` (or its subtree) crossed by this dependency.
    parts?: [OperationRef | StateRef | ConfigRef] # Target-owned `Operation`, `State`, or `Config` parts relied on.

    check:
        len(purpose.strip()) > 0 if purpose is not Undefined and purpose is not None, "Use purpose must be non-empty when set"
        (purpose and len(purpose.strip()) > 0) or (via and len(via) > 0) or (parts and len(parts) > 0), "Use must declare at least one of purpose, via, or parts"

schema Forbid[comp: ComponentRef]:
    """Contextual `Component.forbids` edge linking a forbidden dependency to governing `per` rules or a `reason`.

    `allow_explicit_type_only_imports` applies only to whole TypeScript workspace
    `import type` / `export type` declarations, including `export type *` and
    `export type * as X`. Inline `{ type T }` specifiers and dynamic `import()`
    remain strict. Nearest declarations override inherited boundary options.
    External TypeScript package resolution already excludes type-only references,
    including inline type specifiers, independently of this workspace-boundary flag.

    Examples
    --------
    ```kcl
    ael.Forbid(ref.component("kcl_runtime")) {
        per = [ref.invariant("model_zero_kcl_deps")]
        reason = "Model crate must remain KCL-agnostic."
    }
    ```
    """
    target: ComponentRef = comp
    per?: [ConstraintRef | InvariantRef | DecisionRef] # Governing `Constraint`, `Invariant`, or `Decision` establishing this boundary.
    reason?: str # Concise explanation surfaced in `arch/forbidden-dep` diagnostics.
    allow_explicit_type_only_imports: bool = False # Ignore explicit TypeScript `import type` / `export type` declarations at this boundary only.

    check:
        len(reason.strip()) > 0 if reason is not Undefined and reason is not None, "Forbid reason must be non-empty when set"
        (reason and len(reason.strip()) > 0) or (per and len(per) > 0), "Forbid must declare at least one of per or reason"

schema Component[slug: str](Entity):
    """Bounded subsystem, crate, package, service, or external dependency.

    Bind repo files to internal components via `impl.Bind.code` globs; set `external = True` for third-party deps outside this repo and bind their packages via `impl.Bind.code`.
    """
    id = slug
    kind: "component" = "component"
    _slug?: str = slug
    parent?: ComponentRef # Enclosing parent `Component` (a parent need not claim code itself); children inherit `forbids` and `internal` visibility shields this subtree from outside `parent`.
    external: bool = False # True for third-party deps/services outside this repo (external components accept `impl.package` entries in `impl.Bind.code`, not repo globs).
    visibility: Visibility = "public" # `"public"` or `"internal"` (private to `parent`'s subtree, enforced by `arch/visibility`).
    runtime?: str # Execution environment or integration form (e.g. `"in_process_rust_crate"`, `"subprocess_cli"`).
    uses?: [ComponentRef | Use] # Permitted direct dependencies (bare `ComponentRef` or `ael.Use(...)`).
    forbids?: [ComponentRef | Forbid] # Prohibited dependencies enforced on spec edges and live source imports (`arch/forbidden-dep`).
    implements?: [InterfaceRef] # `Interface`s provided or served by this component.
    consumes?: [InterfaceRef] # `Interface`s called or consumed by this component.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this component.
    preserves?: [InvariantRef] # `Invariant`s actively upheld by this component.

    check:
        id == _slug if _slug, "id must equal the slug `${_slug}`, got `${id}`"

schema Interface[slug: str](Entity):
    """Named boundary contract: API surface, wire protocol, durable format, plugin ABI, or stream."""
    id = slug
    kind: "interface" = "interface"
    _slug?: str = slug
    mechanism: Mechanism # Boundary form (`api`, `wire`, `format`, `plugin`, or `stream`); changes are breaking in `ael diff`.
    compatibility?: str # Versioning, evolution, or deprecation contract (e.g. `"semver 1.x"`).
    delivery?: str # Transport or messaging guarantee (e.g. `"at-least-once"`, `"ordered per partition"`).
    preserves?: [InvariantRef] # `Invariant`s guaranteed across every call or message on this interface.

    check:
        id == _slug if _slug, "id must equal the slug `${_slug}`, got `${id}`"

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
    kind: "state" = "state"
    component: ComponentRef = comp
    _slug?: str = slug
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
        id.endswith("::${_slug}") if _slug, "id must end with the slug `::${_slug}`, got `${id}`"
        (invalidation and len(invalidation) > 0) if form == "cache", "Cache state must declare an invalidation policy"
        (phases and len(phases) > 0) if transitions, "States declaring transitions must declare phases"
        all t in transitions {
            t.from in phases and t.to in phases
        } if transitions and phases, "All transition endpoints must belong to declared phases"
