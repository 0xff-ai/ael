"""Reasoning Facet — Active architectural rationale (`Decision`, `Tradeoff`, `Assumption`).

Explains why today's architecture looks the way it does, what competing commitments are in tension,
and which unproven premises the design relies on. Edit or delete when reversed; Git keeps history.
"""

# Whether a `TradeoffSide` improves or degrades a commitment.
type TradeoffDirection = "improves" | "degrades"

schema Decision[_id: str](Entity):
    """Active architectural choice in force today. Surfaced automatically for every entity in `affects`."""
    id = _id
    kind: "decision" = "decision"
    rejected_alternatives?: {str: str} # Options a future engineer might propose again, keyed by ID. Each value names the concrete cost or failure that ruled the option out.
    motivated_by?: [RequirementRef | InvariantRef | TradeoffRef] # `Requirement`, `Invariant`, or `Tradeoff` refs driving this choice.
    affects: [ComponentRef | ExternRef | InterfaceRef | StateRef | OperationRef | FlowRef] # Non-empty list of entities shaped or constrained by this decision.
    assumes?: [AssumptionRef] # Unverified `Assumption`s this decision depends on.

    check:
        rationale and len(rationale.strip()) > 0, "Decision rationale must be non-empty"
        len(affects) > 0, "Decisions must declare affected entities"
        all k, v in rejected_alternatives { len(k.strip()) > 0 and len(v.strip()) > 0 } if not isnullish(rejected_alternatives), "Decision rejected_alternatives keys and explanations must be non-empty"

schema TradeoffSide:
    """One commitment improved or degraded along a `Tradeoff`."""
    item: RequirementRef | InvariantRef # Distinct commitment (`Requirement` or `Invariant`) affected on this side.
    direction: TradeoffDirection # `"improves"` or `"degrades"`.
    explanation: str # Concrete explanation of how the design improves or degrades `item`.

    check:
        len(explanation.strip()) > 0, "TradeoffSide explanation must be non-empty"

schema Tradeoff[_id: str](Entity):
    """Structural tension between competing commitments. Requires at least one `improves` and one `degrades` side.

    Examples
    --------
    ```kcl
    ael.Tradeoff("fsync_vs_latency") {
        statement = "Fsync every WAL commit instead of batching asynchronously."
        rationale = "Zero acknowledged data loss outweighs single-writer latency."
        sides = [
            ael.TradeoffSide { item = ref.Invariant("wal_before_ack"), direction = "improves", explanation = "Survives power loss." }
            ael.TradeoffSide { item = ref.Requirement("low_latency"), direction = "degrades", explanation = "Adds fsync latency." }
        ]
    }
    ```
    """
    id = _id
    kind: "tradeoff" = "tradeoff"
    through?: [ComponentRef | ExternRef | InterfaceRef | StateRef | OperationRef | FlowRef] # Architecture or behavior entities mediating this tension.
    sides: [TradeoffSide] # At least two distinct commitments with at least one `improves` and one `degrades`.
    assumes?: [AssumptionRef] # Unverified `Assumption`s under which this tradeoff holds.

    check:
        rationale and len(rationale.strip()) > 0, "Tradeoff rationale must be non-empty"
        len(sides) >= 2, "Tradeoff must link at least two competing sides"
        isunique(["${s.item.kind}:${s.item.id}" for s in sides]), "Tradeoff sides must reference distinct items"
        any s in sides { s.direction == "improves" } and any s in sides { s.direction == "degrades" }, "Tradeoff must have at least one improving side and one degrading side"

schema Assumption[_id: str](Entity):
    """Load-bearing unproven premise relied on by `Invariant`, `Decision`, or `Tradeoff` entities."""
    id = _id
    kind: "assumption" = "assumption"
    if_broken: str # What concretely fails or degrades if this premise is false, such as "acknowledged writes vanish after power loss".

    check:
        len(if_broken.strip()) > 0, "Assumption if_broken must be non-empty"
