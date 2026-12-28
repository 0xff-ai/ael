import ael.change
import ael.ref


change.Change("deprecate_legacy") {
    title = "Fixture", statement = "Freeze legacy callers.", rationale = "No new callers."
    base = "HEAD"
    deprecates = [ref.component("legacy")]
}
