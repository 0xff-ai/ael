"""Behavior Facet — Operations, flows, and configuration (`Operation`, `Flow`, `Step`, `EffectSpec`, `Config`).

Captures boundary entry points, transitive side effects, multi-component workflows, and behavior-altering config knobs.
"""

# Transitive runtime hazard tracked by `arch/forbidden-effect`.
type Effect = "blocking" | "allocates" | "io" | "unsafe"

# Execution topology of a `Flow` (`recovery` requires `recovers`).
type FlowMode = "pipeline" | "reconcile" | "loop" | "recovery"

# Lifecycle phase when a `Config` knob is bound.
type ConfigTiming = "compile" | "boot" | "dynamic"

schema EffectSpec:
    """Runtime effect contract declaring direct `has` and forbidden `forbids` hazards."""
    has?: [Effect] # Runtime hazards directly performed here (propagates upward to callers).
    forbids?: [Effect] # Hazards prohibited anywhere in the transitive call graph (including `Step.on_error`).

    check:
        all e in has {
            e not in forbids
        } if (has and forbids), "EffectSpec cannot both declare and forbid the same effect"

schema Operation[comp: ComponentRef, slug: str](Entity):
    """Coarse boundary entry point or operation family owned by a `Component` (`<comp>::<slug>`).

    Cross-component `calls` require `Component.uses` (`arch/undeclared-call`) and respect `forbids` and `visibility`.

    Do not model a dense algorithm or numeric kernel step by step. Declare its interface, invariants, assumptions and failure modes instead.
    """
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    kind: "operation" = "operation"
    component: ComponentRef = comp
    _slug?: str = slug
    interface?: InterfaceRef # `Interface` through which callers invoke this operation.
    calls?: [OperationRef] # Downstream `Operation`s invoked here (checked for uses, forbids, visibility, effects, taint).
    effects?: [Effect] | EffectSpec # Direct hazards list or `EffectSpec` with transitive `forbids`.
    reads?: [StateRef] # `State` entities read here (checked against `State.access` and `Confidentiality`).
    writes?: [StateRef] # `State` entities mutated here (checked against `State.access` and `DataIntegrity`).
    pre?: [str] # Caller-side preconditions required before invocation.
    post?: [str] # Guarantees established on successful return.
    errors?: {str: str} # Map of error names/codes to failure conditions and caller semantics.
    when?: [ConfigGate] # Config gates under which this operation is enabled.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this operation.
    preserves?: [InvariantRef] # `Invariant`s actively upheld by this operation.

    check:
        id.endswith("::${_slug}") if _slug, "id must end with the slug `::${_slug}`, got `${id}`"

schema Step[exec: OperationRef | FlowRef | ComponentRef]:
    """Qualified `Flow.steps` entry attaching an `action` summary and/or `on_error` recovery target.

    Examples
    --------
    ```kcl
    ael.Step(ref.component("card_vault")) {
        action = "Detokenizes PAN inside PCI enclave and authorizes via card_network."
        on_error = ref.component("ledger").operation("void_auth")
    }
    ```
    """
    target: OperationRef | FlowRef | ComponentRef = exec
    action?: str # Concise present-tense description of what `target` does at this step.
    on_error?: OperationRef | FlowRef # Fallback `Operation` or recovery `Flow` invoked on failure.

    check:
        len(action.strip()) > 0 if action is not Undefined and action is not None, "Step action must be non-empty when set"
        (action and len(action.strip()) > 0) or on_error, "Step must declare at least one of action or on_error"

schema Flow[slug: str](Entity):
    """Multi-component pipeline, reconciliation loop, periodic loop, or crash-recovery path."""
    id = slug
    kind: "flow" = "flow"
    _slug?: str = slug
    mode: FlowMode # Topology (`pipeline`, `reconcile`, `loop`, or `recovery`, which requires `recovers`).
    trigger?: OperationRef | str # Entry `Operation` or external event initiating the flow.
    watches?: [StateRef] # `State` entities observed to trigger `reconcile` or `loop` iterations.
    recovers?: [Ref] # Entities restored to a safe state (required when `mode == "recovery"`).
    steps: [OperationRef | FlowRef | ComponentRef | str | Step] # Non-empty ordered steps (bare refs, prose strings, or `ael.Step(...)`).
    effects?: [Effect] | EffectSpec # Hazards declared or transitively forbidden across all steps and `on_error` handlers. A `ComponentRef` step is not looked inside, so its operations' effects are not checked.
    when?: [ConfigGate] # Config gates under which this flow runs.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this flow.
    preserves?: [InvariantRef] # `Invariant`s upheld by this flow's ordering or recovery semantics.

    check:
        id == _slug if _slug, "id must equal the slug `${_slug}`, got `${id}`"
        len(steps) > 0, "Flows must declare at least one step"
        (recovers and len(recovers) > 0) if mode == "recovery", "Recovery flows must declare recovered targets"

schema Config[comp: ComponentRef, slug: str](Entity):
    """Configuration knob that alters behavior, invariants, or tradeoffs.

    Referenced by `ConfigGate`. Both `values` and `default` may be omitted for open-ended
    caller-supplied config strings (e.g. a policy knob with one special value and a catch-all fallback).

    Examples
    --------
    ```kcl
    ael.Config(ref.component("storage"), "sync_mode") {
        set_at = "boot"
        values = ["off", "normal", "full"]
        default = "full"
        statement = "Controls whether commits fsync the WAL before acknowledging callers."
    }
    ```
    """
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    kind: "config" = "config"
    component: ComponentRef = comp
    _slug?: str = slug
    set_at: ConfigTiming = "boot" # When bound: `"compile"`, `"boot"` (default), or `"dynamic"`.
    values?: [str] # Valid enumerated values (validated against `default` and `ConfigGate.any_of`; omit for open-ended strings).
    default?: str # Default value when unset (must belong to `values` if declared; omit for open-ended or unset knobs).

    check:
        id.endswith("::${_slug}") if _slug, "id must end with the slug `::${_slug}`, got `${id}`"
        default in values if (default and values), "Default value must belong to declared values"
