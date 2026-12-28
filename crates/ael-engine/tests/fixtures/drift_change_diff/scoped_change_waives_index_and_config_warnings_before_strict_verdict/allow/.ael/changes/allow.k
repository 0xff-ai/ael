import ael.change
import ael.ref

change.Change("fixtures") {
    title = "Fixture", statement = "Test invalid inputs.", base = "HEAD"
    rationale = "Exercise diagnostics."
    waivers = [
        change.Waiver { rule = "index/manifest-rejected", scope = [ref.component("api")], reason = "Invalid fixture." },
        change.Waiver { rule = "index/source-decoded", scope = [ref.component("api")], reason = "Legacy fixture." },
        change.Waiver { rule = "config/source-root-missing", scope = [ref.component("api")], reason = "Generated folder." }
    ]
}
