import ael.change
import ael.ref

change.Change("waive_a") {
    title = "Fixture", statement = "Migrate the first.", base = "HEAD"
    rationale = "Only the first sibling may use the target temporarily."
    waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [ref.component("a")], reason = "Temporary migration dependency." }]
}
