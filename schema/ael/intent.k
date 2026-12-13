"""Intent Facet — Goals and guarantees (`Requirement`, `Constraint`, `Invariant`, `Measure`).

Captures what the system delivers, external limits, safety/correctness properties, and measured quantities.
Keep intent free of code paths. Attach tests and proofs via `impl.Bind`.
"""

# Classification of an external or policy `Constraint`.
type ConstraintCategory = "platform" | "resource" | "security" | "compatibility" | "policy"

# Classification of an `Invariant` (`safety` and `security` require `verified_by`).
type InvariantCategory = "safety" | "security" | "consistency" | "liveness" | "budget"

schema Requirement[slug: str](Entity):
    """Outcome callers rely on today. Link its provider with `satisfies`. If a test shows only what happened in one case, report that observation. Do not invent a requirement to hold the test."""
    id = slug
    kind = "requirement"
    bounds?: [Bound] # Quantitative SLOs or target thresholds referencing a `Measure`.

schema Constraint[slug: str](Entity):
    """Hard external, platform, resource, compatibility, or policy boundary in force today."""
    id = slug
    kind = "constraint"
    category: ConstraintCategory # Limit class (`platform`, `resource`, `security`, `compatibility`, or `policy`).
    scope: [Ref] # Non-empty list of entities bound by this constraint.
    when?: [ConfigGate] # Config gates limiting this constraint to specific `Config` modes.
    bounds?: [Bound] # Quantitative ceilings or floors enforced by this constraint.

    check:
        len(scope) > 0, "Constraints must declare a non-empty scope"

schema Invariant[slug: str](Entity):
    """Property that must hold throughout its scope under the declared conditions. Link an enforcer with `preserves` (`arch/invariant-coverage`)."""
    id = slug
    kind = "invariant"
    category: InvariantCategory = "safety" # Guarantee class (`safety` and `security` trigger `lint/unverified-invariant` without `verified_by`).
    scope: [Ref] # Non-empty list of entities over which this invariant holds.
    when?: [ConfigGate] # Settings required for this guarantee. Check the other modes, early returns and failures. State any additional runtime condition in the guarantee itself.
    bounds?: [Bound] # Quantitative thresholds backing this invariant.
    assumes?: [AssumptionRef] # Premises the guarantee relies on. Report missing tests separately.

    check:
        len(scope) > 0, "Invariants must declare a non-empty scope"

schema Measure[slug: str](Entity):
    """Named comparable quantity referenced by `Bound` or `TradeoffSide.measures`. Never place in `TradeoffSide.item`."""
    id = slug
    kind = "measure"
    scope: [Ref] # Non-empty list of entities where this quantity is observed or benchmarked.
    unit: str # Non-empty unit used by all `Bound.limit` values (e.g. `"ms"`, `"bytes"`, `"ops/s"`).

    check:
        len(scope) > 0, "Measure must declare a non-empty scope"
        len(unit) > 0, "Measure unit must be non-empty"
