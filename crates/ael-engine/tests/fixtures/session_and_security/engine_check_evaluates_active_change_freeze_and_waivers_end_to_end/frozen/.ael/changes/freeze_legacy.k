import ael.change
import ael.ref


change.Change("freeze_legacy") {
    title = "Fixture", statement = "Freeze legacy callers.", rationale = "Retire legacy first."
    base = "HEAD"
    deprecates = [ref.component("legacy")]
    waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [ref.component("caller")], reason = "Temporary migration waiver." }]
}
