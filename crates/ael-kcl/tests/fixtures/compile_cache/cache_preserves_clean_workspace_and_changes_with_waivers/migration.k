
import ael.change
import ael.ref
change.Change("migration") {
    title = "Fixture", statement = "Migrate core."
    rationale = "Test active waivers."
    waivers = [change.Waiver {
        rule = "arch/forbidden-effect"
        scope = [ref.component("core")]
        reason = "During migration"
    }]
}
