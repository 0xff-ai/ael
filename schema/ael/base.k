"""Core primitives include `Entity`, `Documented`, and the `Ref` hierarchy.

Every core entity inherits `Documented` and `Entity`. Use `import ael.ref` to build typed
references. KCL checks their types and AEL checks that their targets exist.

Write `.ael/` as the system is today. Git keeps the history, so edit or delete an entity once it stops being true.
"""

# Canonical entity kind discriminator across the 10 core AEL kinds.
type EntityKind = "requirement" | "invariant" | "component" | "interface" | "state" | "operation" | "flow" | "decision" | "tradeoff" | "assumption"

schema Ref:
    """Typed handle referencing an AEL entity by `(kind, id)`. Construct via `import ael.ref`."""
    kind: EntityKind # Canonical entity kind of the referenced target.
    id: str # Canonical entity ID (`"slug"` or `"<component>::<slug>"`).

    check:
        len(id) > 0, "reference id must be non-empty"

schema RequirementRef(Ref):
    """Ref to `Requirement` (`ref.Requirement`)."""
    kind = "requirement"

schema InvariantRef(Ref):
    """Ref to `Invariant` (`ref.Invariant`)."""
    kind = "invariant"

schema InterfaceRef(Ref):
    """Ref to `Interface` (`ref.Interface`).

    `purpose` describes one `Component.uses` entry. AEL rejects it on a reference in any other field.
    """
    kind = "interface"
    purpose?: str # Why the component depends on this interface, in the present tense. Must be non-empty when set.

schema StateRef(Ref):
    """Ref to `State` (`ref.Component(...).state(...)`)."""
    kind = "state"

schema OperationRef(Ref):
    """Ref to `Operation` (`ref.Component(...).operation(...)`)."""
    kind = "operation"

schema FlowRef(Ref):
    """Ref to `Flow` (`ref.Flow`)."""
    kind = "flow"

schema DecisionRef(Ref):
    """Ref to `Decision` (`ref.Decision`)."""
    kind = "decision"

schema TradeoffRef(Ref):
    """Ref to `Tradeoff` (`ref.Tradeoff`)."""
    kind = "tradeoff"

schema AssumptionRef(Ref):
    """Ref to `Assumption` (`ref.Assumption`)."""
    kind = "assumption"

schema ComponentRef(Ref):
    """Ref to `Component` (`ref.Component`) with `.operation()` and `.state()` builders.

    `purpose` describes one `Component.uses` entry, `per` and `reason` one `Component.forbids` entry. AEL rejects
    them on a reference in any other field, and `.operation()` and `.state()` do not carry them over.
    """
    kind = "component"
    per?: RequirementRef | InvariantRef | DecisionRef # Recorded `Requirement`, `Invariant` or `Decision` the prohibition follows from.
    reason?: str # Local explanation of the prohibition, for when no recorded entity states it. Must be non-empty when set.
    purpose?: str # Why the component depends on this one, in the present tense. Must be non-empty when set.

    # Build an `OperationRef` with `id = "<component>::<slug>"`.
    operation: (str) -> OperationRef = lambda slug: str -> OperationRef {
        assert len(slug) > 0, "operation slug must be non-empty"
        OperationRef { id = "${id}::${slug}" }
    }

    # Build a `StateRef` with `id = "<component>::<slug>"`.
    state: (str) -> StateRef = lambda slug: str -> StateRef {
        assert len(slug) > 0, "state slug must be non-empty"
        StateRef { id = "${id}::${slug}" }
    }

schema ExternRef(Ref):
    """Ref to `Extern` (`ref.Extern`).

    `purpose`, `per` and `reason` mean the same as on a `ComponentRef` and are valid in the same fields. An `Extern`
    has no operations or states to refer to.
    """
    kind = "component"
    external: True = True # Tells this reference from a `ComponentRef`. AEL compares it with the declaration, then drops it.
    per?: RequirementRef | InvariantRef | DecisionRef # Recorded `Requirement`, `Invariant` or `Decision` the prohibition follows from.
    reason?: str # Local explanation of the prohibition, for when no recorded entity states it. Must be non-empty when set.
    purpose?: str # Why the component depends on this one, in the present tense. Must be non-empty when set.

schema Documented:
    """Shared prose fields for `System`, `Entity`, and `Change`."""
    title: str # Display name of two to six words in sentence case. Keep acronyms and proper nouns as spelled, such as WAL, SQLite or B-Tree.
    statement: str # One present-tense, active-voice sentence of 10 to 25 words. A `Requirement` names the outcome or condition demanded and who imposes it, an `Invariant` the property upheld, a `Decision` the architectural choice, a `Component` its responsibility (an external one, also the facts about it that this design must work around), and an `Operation` its effect and failure behavior. Write a numeric limit here, with its unit or percentile and the load it applies to. Mechanism belongs in `description`. Read the supporting code or source first.
    description?: str # Ordering, enforcement points, edge cases, or mechanism that `statement` leaves out; never restate `statement`. Explain a single file or symbol in its anchor `purpose` instead.
    rationale?: str # Why this design exists (required on `Decision`, `Tradeoff`, and `Change`).

    check:
        len(title) > 0, "title must be non-empty"
        len(statement) > 0, "statement must be non-empty"

schema Entity(Documented):
    """Base schema inherited by all 10 core AEL entity kinds (do not instantiate directly)."""
    id: str # Stable canonical `snake_case` identifier, unique within its `kind`.
    kind: EntityKind # Fixed discriminator set automatically by each concrete entity schema.
    subtype?: str # Optional specialization tag set by repo-local `.ael/ext/*.k` subclasses.

    check:
        len(id) > 0, "Entity id must be non-empty"
