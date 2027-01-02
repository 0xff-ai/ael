"""Core primitives include `Entity`, `Documented`, and the `Ref` hierarchy.

Every core entity inherits `Documented` and `Entity`. Use `import ael.ref` to build typed
references. KCL checks their types and AEL checks that their targets exist.

Write `.ael/` as the system is today. Git keeps the history, so edit or delete an entity once it stops being true.
"""

# Canonical entity kind discriminator across the 11 core AEL kinds.
type EntityKind = "requirement" | "invariant" | "component" | "extern" | "interface" | "state" | "operation" | "flow" | "decision" | "tradeoff" | "assumption"

schema Ref:
    """Typed handle referencing an AEL entity by `(kind, id)`. Construct via `import ael.ref`."""
    kind: EntityKind # Canonical entity kind of the referenced target.
    id: str # ID of the referenced entity, as its declaration names it.

    check:
        len(id.strip()) > 0, "reference id must be non-empty"

schema RequirementRef(Ref):
    """Ref to `Requirement` (`ref.Requirement`)."""
    kind: "requirement" = "requirement"

schema InvariantRef(Ref):
    """Ref to `Invariant` (`ref.Invariant`)."""
    kind: "invariant" = "invariant"

schema InterfaceRef(Ref):
    """Ref to `Interface` (`ref.Interface`).

    `purpose` describes one `Component.uses` entry. AEL rejects it on a reference in any other field.
    """
    kind: "interface" = "interface"
    purpose?: str # Why the component depends on this interface, in the present tense. Must be non-empty when set.

schema StateRef(Ref):
    """Ref to `State` (`ref.State`).

    `condition` describes one `Flow.triggered_by` entry. AEL rejects it on a reference in any other field.
    """
    kind: "state" = "state"
    condition?: str # When a change of this state starts the flow, in the present tense. Must be non-empty when set.

schema OperationRef(Ref):
    """Ref to `Operation` (`ref.Operation`).

    `condition` describes one `Flow.triggered_by` entry. AEL rejects it on a reference in any other field.
    """
    kind: "operation" = "operation"
    condition?: str # When this operation starts the flow, in the present tense. Must be non-empty when set.

schema FlowRef(Ref):
    """Ref to `Flow` (`ref.Flow`)."""
    kind: "flow" = "flow"

schema DecisionRef(Ref):
    """Ref to `Decision` (`ref.Decision`)."""
    kind: "decision" = "decision"

schema TradeoffRef(Ref):
    """Ref to `Tradeoff` (`ref.Tradeoff`)."""
    kind: "tradeoff" = "tradeoff"

schema AssumptionRef(Ref):
    """Ref to `Assumption` (`ref.Assumption`)."""
    kind: "assumption" = "assumption"

schema ComponentRef(Ref):
    """Ref to `Component` (`ref.Component`).

    `purpose` describes one `Component.uses` entry, `per` and `reason` one `Component.forbids` entry. AEL rejects
    them on a reference in any other field.
    """
    kind: "component" = "component"
    per?: RequirementRef | InvariantRef | DecisionRef # Recorded `Requirement`, `Invariant` or `Decision` the prohibition follows from.
    reason?: str # Local explanation of the prohibition, for when no recorded entity states it. Must be non-empty when set.
    purpose?: str # Why the component depends on this one, in the present tense. Must be non-empty when set.

schema ExternRef(Ref):
    """Ref to `Extern` (`ref.Extern`).

    `purpose`, `per` and `reason` mean the same as on a `ComponentRef` and are valid in the same fields. `condition`
    describes one `Flow.triggered_by` entry. An `Extern` owns no operations or states.
    """
    kind: "extern" = "extern"
    per?: RequirementRef | InvariantRef | DecisionRef # Recorded `Requirement`, `Invariant` or `Decision` the prohibition follows from.
    reason?: str # Local explanation of the prohibition, for when no recorded entity states it. Must be non-empty when set.
    purpose?: str # Why the component depends on this one, in the present tense. Must be non-empty when set.
    condition?: str # What it does to start the flow, in the present tense. Must be non-empty when set.

schema Documented:
    """Shared prose fields for `System`, `Entity`, and `Change`."""
    title: str # Display name of two to six words in sentence case. Keep acronyms and proper nouns as spelled, such as WAL, SQLite or B-Tree.
    statement: str # One present-tense, active-voice sentence of 10 to 25 words. A `Requirement` names the outcome or condition demanded and who imposes it, an `Invariant` the property upheld, a `Decision` the architectural choice, a `Component` its responsibility (an external one, also the facts about it that this design must work around), and an `Operation` its effect and failure behavior. Write a numeric limit here, with its unit or percentile and the load it applies to. Mechanism belongs in `description`. Read the supporting code or source first.
    description?: str # Ordering, enforcement points, edge cases, or mechanism that `statement` leaves out; never restate `statement`. Explain a single file or symbol in its anchor `purpose` instead.
    rationale?: str # Why this design exists (required on `Decision`, `Tradeoff`, and `Change`).

    check:
        len(title.strip()) > 0, "title must be non-empty"
        len(statement.strip()) > 0, "statement must be non-empty"
        len(description.strip()) > 0 if not isnullish(description), "description must be non-empty when set"
        len(rationale.strip()) > 0 if not isnullish(rationale), "rationale must be non-empty when set"

schema Bind:
    """What one pack records about the entity that lists it in `binds`. Write the `Bind` of a pack, such as `impl.Bind`.

    Every pack has a `Bind` that inherits from this schema and sets its own fixed `pack`. An entity has at most one per pack.

    Examples
    --------
    ```kcl
    import ael
    import ael.impl
    import ael.ref
    import packs.security as security

    ael.Operation("verify_jwt") {
        owner = ref.Component("gateway")
        title = "Verify JWT"
        statement = "Rejects a request without a valid token."
        binds = [
            impl.Bind {
                code = [impl.Symbol("auth::verify")]
                verifiers = [impl.Symbol("auth_tests::rejects_expired")]
            }
            security.Bind {sanitizes = [ref.Invariant("auth_required")]}
        ]
    }
    ```
    """

schema Entity(Documented):
    """Base schema inherited by all 11 core AEL entity kinds (do not instantiate directly)."""
    id: str # Stable canonical `snake_case` identifier, unique within its `kind`.
    kind: EntityKind # Fixed discriminator set automatically by each concrete entity schema.
    subtype?: str # Optional specialization tag set by repo-local `.ael/ext/*.k` subclasses.
    binds?: [Bind] # At most one `Bind` per pack: `impl.Bind` for code anchors, verifiers and gaps, `security.Bind` for security classification. Write it last.

    check:
        len(id.strip()) > 0, "Entity id must be non-empty"
        len(subtype.strip()) > 0 if not isnullish(subtype), "Entity subtype must be non-empty when set"
