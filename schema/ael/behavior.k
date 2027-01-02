"""Behavior Facet — Operations and flows (`Operation`, `Flow`, `Step`).

Captures boundary entry points and multi-component workflows.
"""

schema Operation[_id: str](Entity):
    """Coarse boundary entry point or operation family that a `Component` owns.

    The ID does not depend on the owner: to move an operation to another component, change `owner`, and every reference stays valid.

    Cross-component `calls` require `Component.uses` (`arch/undeclared-call`) and respect `forbids`.

    Do not model a dense algorithm or numeric kernel step by step. Declare its interface, invariants, assumptions and failure modes instead.
    """
    id = _id
    kind: "operation" = "operation"
    owner: ComponentRef # `Component` that performs this operation.
    exposed_on?: InterfaceRef # `Interface` through which callers reach this operation.
    calls?: [OperationRef] # Downstream `Operation`s invoked here (checked for uses, forbids, taint).
    reads?: [StateRef] # `State` entities read here (checked against `State.access` and `Confidentiality`).
    writes?: [StateRef] # `State` entities mutated here (checked against `State.access` and `DataIntegrity`).
    pre?: [str] # Caller-side preconditions required before invocation.
    post?: [str] # Guarantees established on successful return.
    errors?: {str: str} # Map of error names/codes to failure conditions and caller semantics.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this operation.
    preserves?: [InvariantRef] # `Invariant`s actively upheld by this operation.

    check:
        all p in pre { len(p.strip()) > 0 } if not isnullish(pre), "Operation pre entries must be non-empty"
        all p in post { len(p.strip()) > 0 } if not isnullish(post), "Operation post entries must be non-empty"
        all k, v in errors { len(k.strip()) > 0 and len(v.strip()) > 0 } if not isnullish(errors), "Operation errors keys and descriptions must be non-empty"

schema Step:
    """One entry of `Flow.steps`: something the flow runs, a description of what happens, or both.

    Examples
    --------
    ```kcl
    ael.Step {
        run = ref.Operation("authorize_card")
        action = "Detokenizes PAN inside PCI enclave and authorizes via card_network."
        on_error = ref.Operation("void_auth")
    }
    ```
    """
    run?: OperationRef | FlowRef | ExternRef # What this step runs.
    action?: str # Concise present-tense description of what happens at this step. Required without `run`.
    on_error?: OperationRef | FlowRef # Fallback `Operation` or recovery `Flow` invoked on failure.

    check:
        len(action.strip()) > 0 if action is not Undefined and action is not None, "Step action must be non-empty when set"
        run or action, "Step must declare run or action"

schema Flow[_id: str](Entity):
    """Multi-component pipeline, reconciliation loop, periodic loop, or crash-recovery path."""
    id = _id
    kind: "flow" = "flow"
    triggered_by?: [OperationRef | StateRef | ExternRef] # What starts this flow: an `Operation` that runs, a `State` that changes or an `Extern` that acts. Any one is enough. Set `condition` when it starts the flow only sometimes. Describe a timer or a person in `statement`.
    recovers?: [StateRef | ComponentRef] # Entities that this flow restores to a safe state.
    steps: [Step] # Non-empty ordered steps.
    satisfies?: [RequirementRef] # `Requirement`s fulfilled by this flow.
    preserves?: [InvariantRef] # `Invariant`s upheld by this flow's ordering or recovery semantics.

    check:
        len(steps) > 0, "Flows must declare at least one step"
