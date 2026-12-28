"""Behavior Facet — Operations and flows (`Operation`, `Flow`, `Step`, `EffectSpec`).

Captures boundary entry points, transitive side effects, and multi-component workflows.
"""

# Transitive runtime hazard tracked by `arch/forbidden-effect`.
type Effect = "blocking" | "allocates" | "io" | "unsafe"

# Execution topology of a `Flow` (`recovery` requires `recovers`).
type FlowMode = "pipeline" | "reconcile" | "loop" | "recovery"

schema EffectSpec:
    """Runtime effect contract declaring direct `has` and forbidden `forbids` hazards."""
    has?: [Effect] # Runtime hazards directly performed here (propagates upward to callers).
    forbids?: [Effect] # Hazards prohibited anywhere in the transitive call graph (including `Step.on_error`).

# Checked by the entities and not by `EffectSpec`: KCL gives no authored line for a failed check of a block written as `effects = {...}`.
_effects_are_consistent = lambda effects: [str] | EffectSpec -> bool {
    typeof(effects) == "list" or len([e for e in effects.has or [] if e in (effects.forbids or [])]) == 0
}

schema Operation[_id: str](Entity):
    """Coarse boundary entry point or operation family that a `Component` owns.

    The ID does not depend on the owner: to move an operation to another component, change `owner`, and every reference stays valid.

    Cross-component `calls` require `Component.uses` (`arch/undeclared-call`) and respect `forbids`.

    Do not model a dense algorithm or numeric kernel step by step. Declare its interface, invariants, assumptions and failure modes instead.
    """
    id = _id
    kind = "operation"
    owner: ComponentRef # `Component` that performs this operation.
    exposed_on?: InterfaceRef # `Interface` through which callers reach this operation.
    calls?: [OperationRef] # Downstream `Operation`s invoked here (checked for uses, forbids, effects, taint).
    effects?: [Effect] | EffectSpec # Direct hazards list or `EffectSpec` with transitive `forbids`.
    reads?: [StateRef] # `State` entities read here (checked against `State.access` and `Confidentiality`).
    writes?: [StateRef] # `State` entities mutated here (checked against `State.access` and `DataIntegrity`).
    pre?: [str] # Caller-side preconditions required before invocation.
    post?: [str] # Guarantees established on successful return.
    errors?: {str: str} # Map of error names/codes to failure conditions and caller semantics.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this operation.
    preserves?: [InvariantRef] # `Invariant`s actively upheld by this operation.

    check:
        _effects_are_consistent(effects) if effects, "EffectSpec cannot both declare and forbid the same effect"

schema Step:
    """One entry of `Flow.steps`: something the flow runs, a description of what happens, or both.

    Examples
    --------
    ```kcl
    ael.Step {
        run = ref.Component("card_vault")
        action = "Detokenizes PAN inside PCI enclave and authorizes via card_network."
        on_error = ref.Operation("void_auth")
    }
    ```
    """
    run?: OperationRef | FlowRef | ComponentRef | ExternRef # What this step runs.
    action?: str # Concise present-tense description of what happens at this step. Required without `run`.
    on_error?: OperationRef | FlowRef # Fallback `Operation` or recovery `Flow` invoked on failure.

    check:
        len(action.strip()) > 0 if action is not Undefined and action is not None, "Step action must be non-empty when set"
        run or action, "Step must declare run or action"

schema Flow[_id: str](Entity):
    """Multi-component pipeline, reconciliation loop, periodic loop, or crash-recovery path."""
    id = _id
    kind = "flow"
    mode: FlowMode # Topology (`pipeline`, `reconcile`, `loop`, or `recovery`, which requires `recovers`).
    trigger?: OperationRef | str # Entry `Operation` or external event initiating the flow.
    watches?: [StateRef] # `State` entities observed to trigger `reconcile` or `loop` iterations.
    recovers?: [Ref] # Entities restored to a safe state (required when `mode == "recovery"`).
    steps: [Step] # Non-empty ordered steps.
    effects?: [Effect] | EffectSpec # Hazards declared or transitively forbidden across all steps and `on_error` handlers. A `ComponentRef` step is not looked inside, so its operations' effects are not checked. Neither is an `ExternRef` step.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this flow.
    preserves?: [InvariantRef] # `Invariant`s upheld by this flow's ordering or recovery semantics.

    check:
        _effects_are_consistent(effects) if effects, "EffectSpec cannot both declare and forbid the same effect"
        len(steps) > 0, "Flows must declare at least one step"
        (recovers and len(recovers) > 0) if mode == "recovery", "Recovery flows must declare recovered targets"
