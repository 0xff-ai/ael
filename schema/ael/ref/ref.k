"""Static typed reference constructors (`import ael.ref`).

Write references inline as `ref.<kind>("slug")` or `ref.component("comp").operation("op")` / `.state("st")`.
"""
import ael

# Build a typed `RequirementRef` for `ael.Requirement("<slug>")`.
requirement = lambda slug: str -> ael.RequirementRef { ael.RequirementRef { id = slug } }

# Build a typed `InvariantRef` for `ael.Invariant("<slug>")`.
invariant = lambda slug: str -> ael.InvariantRef { ael.InvariantRef { id = slug } }

# Build a typed `ComponentRef` for `ael.Component("<slug>")` or `ael.Extern("<slug>")` (exposes `.operation()`, `.state()`). In `Component.forbids` only, say why the dependency is prohibited: `per` when it follows from a recorded `Requirement`, `Invariant` or `Decision`, `reason` for a local explanation, or both. In `Component.uses` only, say why the component depends on this one with `purpose`.
component = lambda slug: str, reason: str = Undefined, per: ael.RequirementRef | ael.InvariantRef | ael.DecisionRef = Undefined, purpose: str = Undefined -> ael.ComponentRef {
    ael.ComponentRef { id = slug, reason = reason, per = per, purpose = purpose }
}

# Build a typed `InterfaceRef` for `ael.Interface("<slug>")`. In `Component.uses` only, say why the component depends on it with `purpose`.
interface = lambda slug: str, purpose: str = Undefined -> ael.InterfaceRef { ael.InterfaceRef { id = slug, purpose = purpose } }

# Build a typed `FlowRef` for `ael.Flow("<slug>")`.
flow = lambda slug: str -> ael.FlowRef { ael.FlowRef { id = slug } }

# Build a typed `DecisionRef` for `ael.Decision("<slug>")`.
decision = lambda slug: str -> ael.DecisionRef { ael.DecisionRef { id = slug } }

# Build a typed `TradeoffRef` for `ael.Tradeoff("<slug>")`.
tradeoff = lambda slug: str -> ael.TradeoffRef { ael.TradeoffRef { id = slug } }

# Build a typed `AssumptionRef` for `ael.Assumption("<slug>")`.
assumption = lambda slug: str -> ael.AssumptionRef { ael.AssumptionRef { id = slug } }

# Build a `PhaseRef` for an `ael.Phase("<name>")` of the enclosing `State`. Valid only in `Transition.from` and `Transition.to`.
phase = lambda name: str -> ael.PhaseRef { ael.PhaseRef { name = name } }
