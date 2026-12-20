import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Pure component.", uses = [ref.component("b")] }
ael.Component("b") { title = "B", statement = "IO component." }
ael.Operation(ref.component("b"), "write") { title = "Write", statement = "Performs IO.", effects = ["io"] }
ael.Operation(ref.component("a"), "pure") {
    title = "Pure"
    statement = "Forbids IO transitively."
    effects = ael.EffectSpec { forbids = ["io"] }
    calls = [ref.component("b").operation("write")]
}
