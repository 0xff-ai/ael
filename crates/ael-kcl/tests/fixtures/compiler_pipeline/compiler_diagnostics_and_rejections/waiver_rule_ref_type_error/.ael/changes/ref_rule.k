import ael.change
import ael.ref

change.Change("ref_rule") {
    title = "Fixture", statement = "Ref rule."
    rationale = "Test Waiver.rule type safety."
    waivers = [
        change.Waiver { rule = ref.component("core"), scope = [ref.component("core")], reason = "Invalid ref" }
    ]
}
