import ael.change
import ael.ref

change.Change("migrate_worker") {
    title = "Fixture", statement = "Migrate worker queue."
    rationale = "Eliminate lock contention."
    base = "origin/main"
    motivated_by = [ref.requirement("fast")]
    deprecates = [ref.component("worker")]
    waivers = [
        change.Waiver { rule = "arch/forbidden-effect", scope = [ref.component("worker")], reason = "Transitional blocking call" }
        change.Waiver { rule = "lint/orphan-requirement", scope = [ref.component("worker")], reason = "Transitional requirement staging" }
    ]
}
