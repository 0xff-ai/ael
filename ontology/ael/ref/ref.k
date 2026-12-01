"""Static typed reference constructors (`import ael.ref`).

Write references inline as `ref.<kind>("slug")` or `ref.component("comp").operation("op")` / `.state("st")` / `.config("cfg")`.
"""
import ael

# Build a typed `RequirementRef` for `ael.Requirement("<slug>")`.
requirement = lambda slug: str -> ael.RequirementRef { ael.RequirementRef { id = slug } }

# Build a typed `ConstraintRef` for `ael.Constraint("<slug>")`.
constraint = lambda slug: str -> ael.ConstraintRef { ael.ConstraintRef { id = slug } }

# Build a typed `InvariantRef` for `ael.Invariant("<slug>")`.
invariant = lambda slug: str -> ael.InvariantRef { ael.InvariantRef { id = slug } }

# Build a typed `MeasureRef` for `ael.Measure("<slug>")`.
measure = lambda slug: str -> ael.MeasureRef { ael.MeasureRef { id = slug } }

# Build a typed `ComponentRef` for `ael.Component("<slug>")` (exposes `.operation()`, `.state()`, `.config()`).
component = lambda slug: str -> ael.ComponentRef { ael.ComponentRef { id = slug } }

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
