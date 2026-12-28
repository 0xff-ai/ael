import ael.change
import ael.ref


change.Change("migrate_db") {
    title = "Migrate DB boundary"
    statement = "Temporarily waive legacy app -> db import while migrating."
    rationale = "Tracked DB boundary migration."
    base = "HEAD"
    waivers = [
        change.Waiver {
            rule = "arch/forbidden-dep"
            scope = [ref.component("app")]
            reason = "Tracked migration"
        }
    ]
}
