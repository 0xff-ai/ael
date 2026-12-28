"""Intent Facet — Goals and guarantees (`Requirement`, `Constraint`, `Invariant`, `Measure`).

Captures what the system delivers, external limits, safety/correctness properties, and measured quantities.
Keep intent free of code paths. Attach tests and proofs via `impl.Bind`.
"""

# Classification of an external or policy `Constraint`.
type ConstraintCategory = "platform" | "resource" | "security" | "compatibility" | "policy"

# Classification of an `Invariant` (`safety` and `security` require `verifiers` or `gaps`).
type InvariantCategory = "safety" | "security" | "consistency" | "liveness" | "budget"

schema Requirement[slug: str](Entity):
    """Capability or outcome the system delivers today. Link via `satisfies`."""
    id = slug
    kind: "requirement" = "requirement"
    _slug?: str = slug
    bounds?: [Bound] # Quantitative SLOs or target thresholds referencing a `Measure`.

    check:
        id == _slug if _slug, "id must equal the slug `${_slug}`, got `${id}`"

schema Constraint[slug: str](Entity):
    """Hard external, platform, resource, compatibility, or policy boundary in force today."""
    id = slug
    kind: "constraint" = "constraint"
    _slug?: str = slug
    category: ConstraintCategory # Limit class (`platform`, `resource`, `security`, `compatibility`, or `policy`).
    scope: [Ref] # Non-empty list of entities bound by this constraint.
    when?: [ConfigGate] # Config gates limiting this constraint to specific `Config` modes.
    bounds?: [Bound] # Quantitative ceilings or floors enforced by this constraint.

    check:
        id == _slug if _slug, "id must equal the slug `${_slug}`, got `${id}`"
        len(scope) > 0, "Constraints must declare a non-empty scope"

schema Invariant[slug: str](Entity):
    """Property that must always hold. Must be preserved by an in-scope entity (`arch/invariant-coverage`)."""
    id = slug
    kind: "invariant" = "invariant"
    _slug?: str = slug
    category: InvariantCategory = "safety" # Guarantee class (`safety` and `security` trigger `lint/unverified-invariant` without `verifiers` or `gaps`).
    scope: [Ref] # Non-empty list of entities over which this invariant holds.
    when?: [ConfigGate] # Config gates restricting when this invariant is enforced.
    bounds?: [Bound] # Quantitative thresholds backing this invariant.
    assumes?: [AssumptionRef] # Unverified `Assumption`s this guarantee depends on.

    check:
        id == _slug if _slug, "id must equal the slug `${_slug}`, got `${id}`"
        len(scope) > 0, "Invariants must declare a non-empty scope"

schema Measure[slug: str](Entity):
    """Named comparable quantity referenced by `Bound` or `TradeoffSide.measures`. Never place in `TradeoffSide.item`."""
    id = slug
    kind: "measure" = "measure"
    _slug?: str = slug
    scope: [Ref] # Non-empty list of entities where this quantity is observed or benchmarked.
    unit: str # Non-empty unit used by all `Bound.limit` values (e.g. `"ms"`, `"bytes"`, `"ops/s"`).

    check:
        id == _slug if _slug, "id must equal the slug `${_slug}`, got `${id}`"
        len(scope) > 0, "Measure must declare a non-empty scope"
        len(unit) > 0, "Measure unit must be non-empty"
