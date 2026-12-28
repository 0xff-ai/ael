import ael.change
import ael.ref

change.Change("mig_dep") {
    title = "Fixture", statement = "Temporary forbidden import waiver."
    rationale = "Migration in flight."
    base = "HEAD"
    waivers = [
        change.Waiver { rule = "arch/forbidden-dep", scope = [ref.component("a")], reason = "Temporary call during split." }
        change.Waiver { rule = "drift/signature-changed", scope = [ref.component("b")], reason = "Unused placeholder." }
    ]
}