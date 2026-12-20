import ael.change
import ael.ref

change.Change("bad") {
    title = "Bad waiver"
    statement = "Attempts to waive a spec rule."
    rationale = "Exercise invalid waiver rule."
    waivers = [change.Waiver { rule = "spec/schema", scope = [ref.component("a")], reason = "Not allowed." }]
}
