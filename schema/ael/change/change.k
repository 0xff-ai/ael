"""Evolution Pillar — Temporary migration envelopes (`Change`) and scoped exemptions (`Waiver`).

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
    """Track a migration across pull requests in `.ael/changes/*.k`. Use `deprecates` to block new callers and `waivers` for existing exceptions. Delete the file when the migration ends.

    Examples
    --------
    ```kcl
    change.Change("retire_v1_store") {
        title = "Billing store migration"
        statement = "Billing moves to a store with snapshot isolation."
        rationale = "An invoice can otherwise combine balances from different commits."
        deprecates = [ref.component("v1_store")]
        waivers = [
            change.Waiver {
                rule = "arch/forbidden-dep"
                scope = [ref.component("billing")]
                reason = "Billing writes to both stores until the last account moves."
            }
        ]
    }
    ```
    """
    id: str = "change.${slug}" if slug else ""
    base: str = "main" # Git baseline revision for `deprecates` ratchets (`arch/deprecated-caller`).
    motivated_by: [ael.Ref] = [] # Entities driving this migration (e.g. challenged `AssumptionRef`s, `Requirement`s, `Decision`s).
    deprecates?: [ael.Ref] # Entities being phased out; new callers introduced after `base` fail `arch/deprecated-caller`.
    waivers?: [Waiver] # Scoped rule exemptions active only while this `Change` file exists.

    check:
        len(slug) > 0, "Change slug must be non-empty"
        rationale and len(rationale) > 0, "Change rationale must be non-empty"
