"""Evolution Pillar — Temporary system changes (`Change`) and scoped exemptions (`Waiver`).

Author `Change` files only under `.ael/changes/*.k` (`import ael.change`); delete when done so waivers self-expire.
"""
import ael

schema Waiver:
    """Scoped, self-expiring exemption for one explicit waivable rule slug inside an active `Change`."""
    rule: str # Single explicit waivable rule slug (e.g. `"arch/forbidden-dep"`; run `ael doc rules`).
    scope: [ael.Ref] # Non-empty list of exempted entities (a `ComponentRef` covers its owned sub-entities).
    reason: str # Non-empty explanation of why the temporary violation is acceptable and what removes it.

    check:
        len(rule) > 0, "Waiver rule must be non-empty"
        len(scope) > 0, "Waiver scope must be non-empty"
        len(reason) > 0, "Waiver reason must be non-empty"

schema Change[slug: str](ael.Documented):
    """Active multi-PR system change under `.ael/changes/*.k` coordinating `deprecates` ratchets and `waivers`.

    Adding this file requires accepting the spec edit. Waivers cannot bypass `spec/*` or the
    `drift/*` trust rules `drift/label-modified` and `drift/verifier-modified`.
    `drift/signature-changed` allows scoped waivers.

    Examples
    --------
    ```kcl
    change.Change("retire_v1_store") {
        statement = "Migrate callers from v1_store to v2_store."
        rationale = "v1_store lacks snapshot isolation required by the billing ledger."
        deprecates = [ref.component("v1_store")]
        waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [ref.component("billing")], reason = "Dual-write bridge." }]
    }
    ```
    """
    id: str = "change.${slug}" if slug else ""
    base: str = "main" # Git baseline revision for `deprecates` ratchets (`arch/deprecated-caller`).
    motivated_by: [ael.Ref] = [] # Entities driving this system change (e.g. challenged `AssumptionRef`s, `Requirement`s, `Decision`s).
    deprecates?: [ael.Ref] # Entities being phased out; new callers introduced after `base` fail `arch/deprecated-caller`.
    waivers?: [Waiver] # Scoped rule exemptions active only while this `Change` file exists.

    check:
        len(slug) > 0, "Change slug must be non-empty"
        id == "change.${slug}", "id must equal `change.${slug}`, got `${id}`"
        rationale and len(rationale) > 0, "Change rationale must be non-empty"
