"""Reasoning Facet — Active architectural rationale (`Decision`, `Tradeoff`, `Assumption`).

Explains why today's architecture looks the way it does, what competing commitments are in tension,
and which unproven premises the design relies on. Edit or delete when reversed; Git keeps history.
"""

# Whether a `TradeoffSide` improves or degrades a commitment.
type TradeoffDirection = "improves" | "degrades"

# Status of an `Assumption` (`active` or `challenged`).
type AssumptionStatus = "active" | "challenged"

schema Decision[slug: str](Entity):
    """Active architectural choice in force today. Surfaced automatically for every entity in `affects`."""
    id = slug
    kind: "decision" = "decision"
    _slug?: str = slug
    rejected_alternatives?: {str: str} # Options a future engineer might propose again, keyed by slug. Each value names the concrete cost or failure that ruled the option out.
    motivated_by?: [Ref] # `Requirement`, `Constraint`, `Invariant`, or `Tradeoff` refs driving this choice.
    affects: [Ref] # Non-empty list of entities shaped or constrained by this decision.
    assumes?: [AssumptionRef] # Unverified `Assumption`s this decision depends on.

    check:
        id == _slug if _slug, "id must equal the slug `${_slug}`, got `${id}`"
        rationale and len(rationale) > 0, "Decision rationale must be non-empty"
        len(affects) > 0, "Decisions must declare affected entities"

schema TradeoffSide:
    """One commitment improved or degraded along a `Tradeoff`. Put `MeasureRef`s in `measures`, never `item`."""
    item: RequirementRef | ConstraintRef | InvariantRef # Distinct commitment (`Requirement`, `Constraint`, or `Invariant`) affected on this side.
    direction: TradeoffDirection # `"improves"` or `"degrades"`.
    explanation: str # Concrete explanation of how the design improves or degrades `item`.
    measures?: [MeasureRef] # `Measure`s quantifying this side's magnitude.

    check:
        len(explanation) > 0, "TradeoffSide explanation must be non-empty"

schema Tradeoff[slug: str](Entity):
    """Structural tension between competing commitments. Requires at least one `improves` and one `degrades` side.

    Examples
    --------
    ```kcl
    ael.Tradeoff("fsync_vs_latency") {
        statement = "Fsync every WAL commit instead of batching asynchronously."
        rationale = "Zero acknowledged data loss outweighs single-writer latency."
        sides = [
            ael.TradeoffSide { item = ref.invariant("wal_before_ack"), direction = "improves", explanation = "Survives power loss." }
            ael.TradeoffSide { item = ref.requirement("low_latency"), direction = "degrades", explanation = "Adds fsync latency.", measures = [ref.measure("p99_commit")] }
        ]
    }
    ```
    """
    id = slug
    kind: "tradeoff" = "tradeoff"
    _slug?: str = slug
    via?: [Ref] # Components, operations, states, or configs mediating this tension.
    sides: [TradeoffSide] # At least two distinct commitments with at least one `improves` and one `degrades`.
    assumes?: [AssumptionRef] # Unverified `Assumption`s under which this tradeoff holds.

    check:
        id == _slug if _slug, "id must equal the slug `${_slug}`, got `${id}`"
        rationale and len(rationale) > 0, "Tradeoff rationale must be non-empty"
        len(sides) >= 2, "Tradeoff must link at least two competing sides"
        isunique(["${s.item.kind}:${s.item.id}" for s in sides]), "Tradeoff sides must reference distinct items"
        any s in sides { s.direction == "improves" } and any s in sides { s.direction == "degrades" }, "Tradeoff must have at least one improving side and one degrading side"

schema Assumption[slug: str](Entity):
    """Load-bearing unproven premise relied on by `Invariant`, `Decision`, or `Tradeoff` entities."""
    id = slug
    kind: "assumption" = "assumption"
    _slug?: str = slug
    if_broken: str # What concretely fails or degrades if this premise is false, such as "acknowledged writes vanish after power loss".
    status: AssumptionStatus = "active" # `"active"` (default) or `"challenged"` (triggers `lint/challenged-assumption`).

    check:
        id == _slug if _slug, "id must equal the slug `${_slug}`, got `${id}`"
        len(if_broken) > 0, "Assumption if_broken must be non-empty"
