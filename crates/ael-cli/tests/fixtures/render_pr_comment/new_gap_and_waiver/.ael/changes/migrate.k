import ael.change
import ael.ref
change.Change("migrate") {
    title = "Migration", statement = "Move core.", base = "HEAD"
    rationale = "In stages."
    waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [ref.component("core")], reason = "Temporary dependency" }]
}
