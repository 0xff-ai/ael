"""Evolution Pillar — Temporary system changes (`Change`) and scoped exemptions (`Waiver`).

Author `Change` files only under `.ael/changes/*.k` (`import ael.change`); delete when done so waivers self-expire.
"""
import ael

schema Waiver:
    """Scoped, self-expiring exemption for one explicit waivable rule ID inside an active `Change`."""
    rule: str # Single explicit waivable rule ID (e.g. `"arch/forbidden-dep"`; run `ael doc rules`).
    scope: [ael.Ref] # Non-empty list of exempted entities (a `ComponentRef` covers its owned sub-entities).
    reason: str # Non-empty explanation of why the temporary violation is acceptable and what removes it.

    check:
        len(rule.strip()) > 0, "Waiver rule must be non-empty"
        len(scope) > 0, "Waiver scope must be non-empty"
        len(reason.strip()) > 0, "Waiver reason must be non-empty"

schema Change[_id: str](ael.Documented):
    """Active multi-PR system change under `.ael/changes/*.k` coordinating `deprecates` ratchets and `waivers`.

    Adding this file requires accepting the spec edit. Waivers cannot bypass `spec/*` or the
    `drift/*` trust rule `drift/verifier-modified`.
    `drift/signature-changed` allows scoped waivers.

    Examples
    --------
    ```kcl
    change.Change("retire_v1_store") {
        statement = "Migrate callers from v1_store to v2_store."
        rationale = "v1_store lacks snapshot isolation required by the billing ledger."
        deprecates = [ref.Component("v1_store")]
        waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [ref.Component("billing")], reason = "Dual-write bridge." }]
    }
    ```
    """
    id: str = "change.${_id}" if _id else ""
    base: str = "main" # Git baseline revision for `deprecates` ratchets (`arch/deprecated-caller`).
    motivated_by: [ael.RequirementRef | ael.InvariantRef | ael.DecisionRef | ael.TradeoffRef | ael.AssumptionRef] = [] # Entities driving this system change (e.g. `AssumptionRef`s, `Requirement`s, `Decision`s).
    deprecates?: [ael.ComponentRef | ael.ExternRef | ael.InterfaceRef | ael.StateRef | ael.OperationRef] # Entities being phased out; new callers introduced after `base` fail `arch/deprecated-caller`.
    waivers?: [Waiver] # Scoped rule exemptions active only while this `Change` file exists.

    check:
        len(_id.strip()) > 0, "Change ID must be non-empty"
        id == "change.${_id}" if not isnullish(_id), "id must equal `change.${_id}`, got `${id}`"
        len(base.strip()) > 0, "Change base must be non-empty"
        rationale and len(rationale.strip()) > 0, "Change rationale must be non-empty"
