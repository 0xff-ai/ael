import ael.change
import ael.ref

change.Change("bad_waiver") {
    title = "Fixture", statement = "Illegal waivers."
    rationale = "Test non-waivable and unknown rule validation."
    waivers = [
        change.Waiver { rule = "arch/deprecated-caller", scope = [ref.component("core")], reason = "Cannot waive deprecation" }
        change.Waiver { rule = "spec/*", scope = [ref.component("core")], reason = "Cannot waive model category" }
        change.Waiver { rule = "drift", scope = [ref.component("core")], reason = "Cannot waive bare category" }
        change.Waiver { rule = "bogus/not-a-rule", scope = [ref.component("core")], reason = "Unknown slug" }
    ]
}
