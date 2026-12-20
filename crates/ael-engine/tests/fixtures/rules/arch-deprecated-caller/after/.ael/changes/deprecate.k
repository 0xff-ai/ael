import ael.change
import ael.ref

change.Change("retire_old") {
    title = "Retire old"
    statement = "Phase out old component."
    rationale = "Exercise deprecated caller ratchet."
    base = "HEAD"
    deprecates = [ref.component("old")]
}
