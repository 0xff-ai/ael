import ael.change
import ael.ref
change.Change("waive") { title = "Waive", statement = "Temp.", rationale = "Test.", base = "HEAD", waivers = [change.Waiver { rule = "arch/forbidden-dep", scope = [ref.component("app")], reason = "Test" }] }
