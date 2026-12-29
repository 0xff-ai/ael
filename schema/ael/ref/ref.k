"""Static typed reference constructors (`import ael.ref`).

Write references inline as `ref.<kind>("slug")` or `ref.component("comp").operation("op")` / `.state("st")`.
"""
import ael

# Build a typed `RequirementRef` for `ael.Requirement("<slug>")`.
requirement = lambda slug: str -> ael.RequirementRef { ael.RequirementRef { id = slug } }

# Build a typed `InvariantRef` for `ael.Invariant("<slug>")`.
invariant = lambda slug: str -> ael.InvariantRef { ael.InvariantRef { id = slug } }

# Build a typed `ComponentRef` for `ael.Component("<slug>")` (exposes `.operation()`, `.state()`). In `Component.forbids` only, say why the dependency is prohibited: `per` when it follows from a recorded `Requirement`, `Invariant` or `Decision`, `reason` for a local explanation, or both.
component = lambda slug: str, reason: str = Undefined, per: ael.RequirementRef | ael.InvariantRef | ael.DecisionRef = Undefined, allow_explicit_type_only_imports: bool = Undefined -> ael.ComponentRef {
    ael.ComponentRef { id = slug, reason = reason, per = per, allow_explicit_type_only_imports = allow_explicit_type_only_imports }
}

# Build a typed `InterfaceRef` for `ael.Interface("<slug>")`.
interface = lambda slug: str -> ael.InterfaceRef { ael.InterfaceRef { id = slug } }

# Build a typed `FlowRef` for `ael.Flow("<slug>")`.
flow = lambda slug: str -> ael.FlowRef { ael.FlowRef { id = slug } }

# Build a typed `DecisionRef` for `ael.Decision("<slug>")`.
decision = lambda slug: str -> ael.DecisionRef { ael.DecisionRef { id = slug } }

# Build a typed `TradeoffRef` for `ael.Tradeoff("<slug>")`.
tradeoff = lambda slug: str -> ael.TradeoffRef { ael.TradeoffRef { id = slug } }

# Build a typed `AssumptionRef` for `ael.Assumption("<slug>")`.
assumption = lambda slug: str -> ael.AssumptionRef { ael.AssumptionRef { id = slug } }
