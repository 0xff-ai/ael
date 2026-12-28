"""Intent Facet — Goals and guarantees (`Requirement`, `Constraint`, `Invariant`, `Regime`).

Captures what the system delivers, external limits, and safety/correctness properties.
Keep intent free of code paths. Attach tests and proofs via `impl.Bind`.
"""

# Classification of an external or policy `Constraint`.
type ConstraintCategory = "platform" | "resource" | "security" | "compatibility" | "policy"

# Classification of an `Invariant` (`safety` and `security` require `verifiers` or `gaps`).
type InvariantCategory = "safety" | "security" | "consistency" | "liveness" | "budget"

schema Regime:
    """Set of conditions under which a guarantee holds. Empty here: each repository declares its dimensions by extending it in `.ael/ext/`.

    Give every dimension the type of a list of string literals, so that KCL rejects an unknown value.
    Every field set in one regime must match, and a field matches if the system's value is one of those listed.
    An unset field leaves its dimension open.

    Add a field only when some `holds_in` uses it (`lint/unused-regime-field`). A regime captures variants in
    guarantees, not the system's settings: a cache size that only changes speed is not a dimension.

    Examples
    --------
    ```kcl
    # .ael/ext/regime.k
    import ael

    schema Regime(ael.Regime):
        journal_mode?: ["DELETE" | "TRUNCATE" | "PERSIST" | "MEMORY" | "WAL" | "OFF"]
        synchronous?: ["OFF" | "NORMAL" | "FULL" | "EXTRA"]
    ```
    """

schema Requirement[slug: str](Entity):
    """Capability or outcome the system delivers today. Link via `satisfies`.

    State a numeric limit in `statement`, with its unit or percentile and the load it applies to, and attach the
    benchmark through `verifiers` in `impl.Bind`. The same applies to `Constraint` and `Invariant`.

    Examples
    --------
    ```kcl
    ael.Requirement("bounded_confirm_latency") {
        title = "Bounded confirm latency"
        statement = "Payment confirmation completes within 400 ms at p99 under peak load."
    }
    impl.Bind(ref.requirement("bounded_confirm_latency")) {
        verifiers = [impl.symbol("latency_benches::bench_confirm_p99_peak")]
    }
    ```
    """
    id = slug
    kind = "requirement"

schema Constraint[slug: str](Entity):
    """Hard external, platform, resource, compatibility, or policy boundary in force today."""
    id = slug
    kind = "constraint"
    category: ConstraintCategory # Limit class (`platform`, `resource`, `security`, `compatibility`, or `policy`).
    scope: [Ref] # Non-empty list of entities bound by this constraint.
    holds_in?: [Regime] # Regimes in which this constraint applies; any one is enough. Omit it if the constraint always applies.

    check:
        len(scope) > 0, "Constraints must declare a non-empty scope"
        len(holds_in) > 0 if holds_in is not Undefined and holds_in is not None, "holds_in must list at least one regime; omit it if the guarantee always holds"
        all regime in holds_in {
            any _, values in regime { values is not None and values is not Undefined }
        } if holds_in, "every regime in holds_in must set at least one field"
        all regime in holds_in {
            all _, values in regime {
                values is None or values is Undefined or (typeof(values) == "list" and len(values) > 0 and all_true([typeof(value) == "str" for value in values]))
            }
        } if holds_in, "every regime field must be a non-empty list of strings"

schema Invariant[slug: str](Entity):
    """Property that holds always, or in every regime listed in `holds_in`. Must be preserved by an in-scope entity (`arch/invariant-coverage`).

    Examples
    --------
    ```kcl
    ael.Invariant("wal_commit_durable") {
        title = "WAL commits are durable"
        statement = "An acknowledged commit survives power loss."
        scope = [ref.component("wal")]
        holds_in = [ext.Regime {journal_mode = ["WAL"], synchronous = ["FULL", "EXTRA"]}]
    }
    ```
    """
    id = slug
    kind = "invariant"
    category: InvariantCategory = "safety" # Guarantee class (`safety` and `security` trigger `lint/unverified-invariant` without `verifiers` or `gaps`).
    scope: [Ref] # Non-empty list of entities over which this invariant holds.
    holds_in?: [Regime] # Regimes in which this invariant holds; any one is enough. Omit it if the invariant always holds.
    assumes?: [AssumptionRef] # Unverified `Assumption`s this guarantee depends on.

    check:
        len(scope) > 0, "Invariants must declare a non-empty scope"
        len(holds_in) > 0 if holds_in is not Undefined and holds_in is not None, "holds_in must list at least one regime; omit it if the guarantee always holds"
        all regime in holds_in {
            any _, values in regime { values is not None and values is not Undefined }
        } if holds_in, "every regime in holds_in must set at least one field"
        all regime in holds_in {
            all _, values in regime {
                values is None or values is Undefined or (typeof(values) == "list" and len(values) > 0 and all_true([typeof(value) == "str" for value in values]))
            }
        } if holds_in, "every regime field must be a non-empty list of strings"
