import ael.change
import ael.ref

change.Change("migrate") {
    title = "Migrate", statement = "Replace clock assumption."
    rationale = "Adopt hybrid logical clocks."
    motivated_by = [ref.assumption("addressed")]
    waivers = [
        change.Waiver {
            rule = "spec/*"
            scope = [ref.component("core")]
            reason = "Invalid non-waivable category."
        }
    ]
}
