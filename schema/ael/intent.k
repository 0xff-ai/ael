"""Intent Facet — Goals and guarantees (`Requirement`, `Invariant`, `Regime`).

Captures what is demanded of the system and the properties it maintains.
Keep code paths out of the prose. Attach tests and proofs with `impl.Bind` in `binds`.
"""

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

schema Requirement[_id: str](Entity):
    """Outcome or condition that users, a platform or a policy demand, and the system meets today. Link via `satisfies`.

    Say in `statement` who imposes it, unless it is the system's users. A property that a single state or step of the
    running system could break is an `Invariant`, even if someone imposes it or the promise spans many releases.

    State a numeric limit in `statement`, with its unit or percentile and the load it applies to, and attach the
    benchmark through `verifiers` in `impl.Bind`. The same applies to `Invariant`.

    Examples
    --------
    ```kcl
    ael.Requirement("bounded_confirm_latency") {
        title = "Bounded confirm latency"
        statement = "Payment confirmation completes within 400 ms at p99 under peak load."
        binds = [impl.Bind {verifiers = [impl.Symbol("bench_confirm_p99_peak")]}]
    }
    ```
    """
    id = _id
    kind: "requirement" = "requirement"

schema Invariant[_id: str](Entity):
    """Property that holds always, or in every regime listed in `holds_in`. A single state or step of the running system could break it. Must be preserved by an in-scope entity (`arch/invariant-coverage`).

    Examples
    --------
    ```kcl
    ael.Invariant("wal_commit_durable") {
        title = "WAL commits are durable"
        statement = "An acknowledged commit survives power loss."
        scope = [ref.Component("wal")]
        holds_in = [ext.Regime {journal_mode = ["WAL"], synchronous = ["FULL", "EXTRA"]}]
    }
    ```
    """
    id = _id
    kind: "invariant" = "invariant"
    category: InvariantCategory = "safety" # Guarantee class (`safety` and `security` trigger `lint/unverified-invariant` without `verifiers` or `gaps`).
    scope: [ComponentRef | ExternRef | InterfaceRef | StateRef | OperationRef | FlowRef] # Non-empty list of entities over which this invariant holds.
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
