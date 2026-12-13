"""Reasoning Facet — Active architectural rationale (`Decision`, `Tradeoff`, `Assumption`).

Explains why today's architecture looks the way it does, what competing commitments are in tension,
and which unverified premises the design relies on. Edit or delete when reversed; Git owns history.
"""

# Whether a `TradeoffSide` improves or degrades a commitment.
type TradeoffDirection = "improves" | "degrades"

# Status of an `Assumption` (`active` or `challenged`).
type AssumptionStatus = "active" | "challenged"

schema Decision[slug: str](Entity):
    """Active architectural choice in force today. Surfaced automatically for every entity in `governs`."""
    id = slug
    kind = "decision"
    rejected_alternatives?: {str: str} # Options a future engineer might propose again, keyed by slug. Each value names the concrete cost or failure that ruled the option out.
    motivated_by?: [Ref] # `Requirement`, `Constraint`, `Invariant`, or `Tradeoff` refs driving this choice.
    governs: [Ref] # Non-empty list of entities shaped or constrained by this decision.
    assumes?: [AssumptionRef] # Unverified `Assumption`s this decision depends on.

    check:
        rationale and len(rationale) > 0, "Decision rationale must be non-empty"
        len(governs) > 0, "Decisions must declare governed entities"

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
        title = "Confirmation latency"
        statement = "In full sync mode, each new commit waits for the journal to sync before confirmation."
        rationale = "Losing a confirmed entry costs more than delaying the reply."
        sides = [
            ael.TradeoffSide { item = ref.invariant("wal_before_ack"), direction = "improves", explanation = "A failed sync prevents confirmation." }
            ael.TradeoffSide { item = ref.requirement("low_latency"), direction = "degrades", explanation = "Slow storage delays new confirmations.", measures = [ref.measure("p99_commit")] }
        ]
    }
    ```
    """
    id = slug
    kind = "tradeoff"
    via?: [Ref] # Components, operations, states, or configs mediating this tension.
    sides: [TradeoffSide] # At least two distinct commitments with at least one `improves` and one `degrades`.
    assumes?: [AssumptionRef] # Unverified `Assumption`s under which this tradeoff holds.

    check:
        rationale and len(rationale) > 0, "Tradeoff rationale must be non-empty"
        len(sides) >= 2, "Tradeoff must link at least two competing sides"
        isunique(["${s.item.kind}:${s.item.id}" for s in sides]), "Tradeoff sides must reference distinct items"
        any s in sides { s.direction == "improves" } and any s in sides { s.direction == "degrades" }, "Tradeoff must have at least one improving side and one degrading side"

schema Assumption[slug: str](Entity):
    """Load-bearing unverified premise relied on by `Invariant`, `Decision`, or `Tradeoff` entities."""
    id = slug
    kind = "assumption"
    if_broken: str # What concretely fails or degrades if this premise is false, such as "acknowledged writes vanish after power loss".
    status: AssumptionStatus = "active" # `"active"` (default) or `"challenged"` (triggers `lint/challenged-assumption`).

    check:
        len(if_broken) > 0, "Assumption if_broken must be non-empty"
