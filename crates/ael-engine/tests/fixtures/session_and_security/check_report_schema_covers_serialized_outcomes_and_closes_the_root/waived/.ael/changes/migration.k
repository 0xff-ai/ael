import ael.change
import ael.ref


change.Change("migration") {
    title = "Fixture", statement = "Temporarily use the Git library."
    rationale = "Migration in progress."
    base = "HEAD"
    waivers = [
        change.Waiver { rule = "arch/forbidden-dep", scope = [ref.component("core")], reason = "Temporary." }
        change.Waiver { rule = "drift/signature-changed", scope = [ref.component("core")], reason = "Unused." }
    ]
}
