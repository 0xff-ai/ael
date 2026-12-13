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
    """One caller contract owned by a `Component` (`<comp>::<slug>`). Share it across implementations with the same obligations.
    Check early returns, deferred work and partial failures. When conditions overlap, check which one decides the result.
    For concurrent work, check what the reply establishes about completion. Keep a clause only if it changes what a caller or editor needs to know.

    Cross-component `calls` require `Component.uses` (`arch/undeclared-call`) and respect `forbids` and `visibility`.

    For a dense algorithm or numeric kernel, describe the interface, invariants, assumptions and failure modes. Leave the individual steps in the code.

    Examples
    --------
    ```kcl
    ael.Operation(ref.component("jobs"), "submit") {
        title = "Submit a job"
        statement = "The queue accepts each key at most once. A retry of an accepted key returns the original receipt even when the queue is full or closed."
        post = ["A receipt confirms acceptance only. The job can finish before or after the reply."]
        errors = {
            Full = "The queue rejects a new key without evicting any job. Retry when space is available."
            Closed = "Retrying a new key on this queue cannot succeed."
        }
    }
    ```
    """
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    kind = "operation"
    component: ComponentRef = comp
    interface?: InterfaceRef # `Interface` through which callers invoke this operation.
    calls?: [OperationRef] # Operations invoked here (checked for uses, forbids, visibility, effects and taint). A called operation's `when` applies to that operation alone.
    effects?: [Effect] | EffectSpec # Direct hazards list or `EffectSpec` with transitive `forbids`.
    reads?: [StateRef] # `State` entities read here (checked against `State.access` and `Confidentiality`).
    writes?: [StateRef] # `State` entities mutated here (checked against `State.access` and `DataIntegrity`).
    pre?: [str] # What the caller must do before invoking the operation. Omit internal checks and configuration switches.
    post?: [str] # Additional outcomes on normal return, including skips or deferrals. Each entry stands alone. State which returns it covers. Omit claims already in the statement, effects or preserved invariants.
    errors?: {str: str} # Map each failure to its consequence and the caller's remedy. Keep normal skips and deferrals out of this field.
    when?: [ConfigGate] # Settings required to enable the operation. If only a guarantee changes, gate that guarantee.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this operation.
    preserves?: [InvariantRef] # Link the invariants this operation upholds. Keep each guarantee and its conditions on the invariant.

schema Step[exec: OperationRef | FlowRef | ComponentRef]:
    """Qualified `Flow.steps` entry attaching an `action` summary and/or `on_error` recovery target.

    Examples
    --------
    ```kcl
    ael.Step(ref.component("card_vault")) {
        action = "Resolves the card number inside the PCI boundary and requests authorization from the card network."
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
    kind = "flow"
    mode: FlowMode # Topology (`pipeline`, `reconcile`, `loop`, or `recovery`, which requires `recovers`).
    trigger?: OperationRef | str # Entry `Operation` or external event initiating the flow.
    watches?: [StateRef] # `State` entities observed to trigger `reconcile` or `loop` iterations.
    recovers?: [Ref] # Entities restored to a safe state (required when `mode == "recovery"`).
    steps: [OperationRef | FlowRef | ComponentRef | str | Step] # List the steps in order on this path. Use a bare reference unless a step needs an action or a failure handler.
    effects?: [Effect] | EffectSpec # Hazards declared or transitively forbidden across all steps and `on_error` handlers. A `ComponentRef` step is not looked inside, so its operations' effects are not checked.
    when?: [ConfigGate] # Settings that select this path. Give mutually exclusive recovery paths separate gates.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this flow.
    preserves?: [InvariantRef] # `Invariant`s upheld by this flow's ordering or recovery semantics.

    check:
        len(steps) > 0, "Flows must declare at least one step"
        (recovers and len(recovers) > 0) if mode == "recovery", "Recovery flows must declare recovered targets"

schema Config[comp: ComponentRef, slug: str](Entity):
    """A setting that changes behavior. Record a known setting even if it changes an outcome without disabling an operation.

    Referenced by `ConfigGate`. Both `values` and `default` may be omitted for open-ended
    caller-supplied config strings (e.g. a policy knob with one special value and a catch-all fallback).

    Examples
    --------
    ```kcl
    ael.Config(ref.component("storage"), "sync_mode") {
        title = "Sync policy"
        set_at = "boot"
        values = ["off", "normal", "full"]
        default = "full"
        statement = "Selects how long confirmation waits for stable storage."
    }
    ```
    """
    id = "${comp.id}::${slug}" if (comp and len(slug) > 0) else ""
    kind = "config"
    component: ComponentRef = comp
    set_at: ConfigTiming = "boot" # When the setting takes effect. Omission means boot. Use dynamic for runtime changes. If timing is unknown, describe the condition on the affected guarantee and leave this Config undeclared.
    values?: [str] # Exact choices checked against `default` and `ConfigGate.any_of`. For open values or numeric intervals, describe the domain and omit this list.
    default?: str # Value used when unset. Omit if unknown. Must belong to `values` when declared.

    check:
        default in values if (default and values), "Default value must belong to declared values"
