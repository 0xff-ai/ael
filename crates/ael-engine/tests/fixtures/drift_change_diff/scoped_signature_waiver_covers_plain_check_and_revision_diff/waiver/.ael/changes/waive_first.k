import ael.change
import ael.ref

change.Change("waive_first") {
    title = "Fixture", statement = "Migrate the first.", base = "HEAD"
    rationale = "The second operation still depends on the signature."
    waivers = [change.Waiver { rule = "drift/signature-changed", scope = [ref.component("core").operation("first")], reason = "It accepts the new signature." }]
}
