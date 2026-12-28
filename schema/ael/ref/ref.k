"""Static typed reference constructors (`import ael.ref`).

A reference is the declaration with `ael` replaced by `ref`: `ref.Component("wal")` refers to `ael.Component("wal")`.
Write it inline.
"""
import ael

# Build a typed `RequirementRef` for `ael.Requirement("<id>")`.
Requirement = lambda id: str -> ael.RequirementRef { ael.RequirementRef { id = id } }

# Build a typed `InvariantRef` for `ael.Invariant("<id>")`.
Invariant = lambda id: str -> ael.InvariantRef { ael.InvariantRef { id = id } }

# Build a typed `ComponentRef` for `ael.Component("<id>")`. In `Component.forbids` only, say why the dependency is prohibited: `per` when it follows from a recorded `Requirement`, `Invariant` or `Decision`, `reason` for a local explanation, or both. In `Component.uses` only, say why the component depends on this one with `purpose`.
Component = lambda id: str, reason: str = Undefined, per: ael.RequirementRef | ael.InvariantRef | ael.DecisionRef = Undefined, purpose: str = Undefined -> ael.ComponentRef {
    ael.ComponentRef { id = id, reason = reason, per = per, purpose = purpose }
}

# Build a typed `ExternRef` for `ael.Extern("<id>")`. Takes the same `per`, `reason` and `purpose` as `ref.Component`, in the same fields. In `Flow.triggered_by` only, say when it starts the flow with `condition`.
Extern = lambda id: str, reason: str = Undefined, per: ael.RequirementRef | ael.InvariantRef | ael.DecisionRef = Undefined, purpose: str = Undefined, condition: str = Undefined -> ael.ExternRef {
    ael.ExternRef { id = id, reason = reason, per = per, purpose = purpose, condition = condition }
}

# Build a typed `InterfaceRef` for `ael.Interface("<id>")`. In `Component.uses` only, say why the component depends on it with `purpose`.
Interface = lambda id: str, purpose: str = Undefined -> ael.InterfaceRef { ael.InterfaceRef { id = id, purpose = purpose } }

# Build a typed `StateRef` for `ael.State("<id>")`. In `Flow.triggered_by` only, say when a change starts the flow with `condition`.
State = lambda id: str, condition: str = Undefined -> ael.StateRef { ael.StateRef { id = id, condition = condition } }

# Build a typed `OperationRef` for `ael.Operation("<id>")`. In `Flow.triggered_by` only, say when it starts the flow with `condition`.
Operation = lambda id: str, condition: str = Undefined -> ael.OperationRef { ael.OperationRef { id = id, condition = condition } }

# Build a typed `FlowRef` for `ael.Flow("<id>")`.
Flow = lambda id: str -> ael.FlowRef { ael.FlowRef { id = id } }

# Build a typed `DecisionRef` for `ael.Decision("<id>")`.
Decision = lambda id: str -> ael.DecisionRef { ael.DecisionRef { id = id } }

# Build a typed `TradeoffRef` for `ael.Tradeoff("<id>")`.
Tradeoff = lambda id: str -> ael.TradeoffRef { ael.TradeoffRef { id = id } }

# Build a typed `AssumptionRef` for `ael.Assumption("<id>")`.
Assumption = lambda id: str -> ael.AssumptionRef { ael.AssumptionRef { id = id } }

# Build a `PhaseRef` for an `ael.Phase("<name>")` of the enclosing `State`. Valid only in `Transition.from` and `Transition.to`.
Phase = lambda name: str -> ael.PhaseRef { ael.PhaseRef { name = name } }
