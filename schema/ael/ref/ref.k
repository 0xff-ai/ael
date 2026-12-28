"""Static typed reference constructors (`import ael.ref`).

A reference is the declaration with `ael` replaced by `ref`: `ref.Component("wal")` refers to `ael.Component("wal")`.
Write it inline.
"""
import ael

# Build a typed `RequirementRef` for `ael.Requirement("<slug>")`.
Requirement = lambda slug: str -> ael.RequirementRef { ael.RequirementRef { id = slug } }

# Build a typed `InvariantRef` for `ael.Invariant("<slug>")`.
Invariant = lambda slug: str -> ael.InvariantRef { ael.InvariantRef { id = slug } }

# Build a typed `ComponentRef` for `ael.Component("<id>")`. In `Component.forbids` only, say why the dependency is prohibited: `per` when it follows from a recorded `Requirement`, `Invariant` or `Decision`, `reason` for a local explanation, or both. In `Component.uses` only, say why the component depends on this one with `purpose`.
Component = lambda slug: str, reason: str = Undefined, per: ael.RequirementRef | ael.InvariantRef | ael.DecisionRef = Undefined, purpose: str = Undefined -> ael.ComponentRef {
    ael.ComponentRef { id = slug, reason = reason, per = per, purpose = purpose }
}

# Build a typed `ExternRef` for `ael.Extern("<slug>")`. Takes the same `per`, `reason` and `purpose` as `ref.Component`, in the same fields.
Extern = lambda slug: str, reason: str = Undefined, per: ael.RequirementRef | ael.InvariantRef | ael.DecisionRef = Undefined, purpose: str = Undefined -> ael.ExternRef {
    ael.ExternRef { id = slug, reason = reason, per = per, purpose = purpose }
}

# Build a typed `InterfaceRef` for `ael.Interface("<slug>")`. In `Component.uses` only, say why the component depends on it with `purpose`.
Interface = lambda slug: str, purpose: str = Undefined -> ael.InterfaceRef { ael.InterfaceRef { id = slug, purpose = purpose } }

# Build a typed `StateRef` for `ael.State("<id>")`.
State = lambda id: str -> ael.StateRef { ael.StateRef { id = id } }

# Build a typed `OperationRef` for `ael.Operation("<id>")`.
Operation = lambda id: str -> ael.OperationRef { ael.OperationRef { id = id } }

# Build a typed `FlowRef` for `ael.Flow("<slug>")`.
Flow = lambda slug: str -> ael.FlowRef { ael.FlowRef { id = slug } }

# Build a typed `DecisionRef` for `ael.Decision("<slug>")`.
Decision = lambda slug: str -> ael.DecisionRef { ael.DecisionRef { id = slug } }

# Build a typed `TradeoffRef` for `ael.Tradeoff("<slug>")`.
Tradeoff = lambda slug: str -> ael.TradeoffRef { ael.TradeoffRef { id = slug } }

# Build a typed `AssumptionRef` for `ael.Assumption("<slug>")`.
Assumption = lambda slug: str -> ael.AssumptionRef { ael.AssumptionRef { id = slug } }

# Build a `PhaseRef` for an `ael.Phase("<slug>")` of the enclosing `State`. Valid only in `Transition.from` and `Transition.to`.
Phase = lambda slug: str -> ael.PhaseRef { ael.PhaseRef { name = slug } }
