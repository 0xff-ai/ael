import ael.change
import ael.ref


change.Change("migration") {
    title = "Fixture", statement = "Migrate legacy callers.", rationale = "Freeze the callers."
    base = "migration-base"
    deprecates = [ref.component("legacy")]
}
