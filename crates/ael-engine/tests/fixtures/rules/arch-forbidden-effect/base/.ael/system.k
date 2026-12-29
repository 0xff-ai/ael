import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Pure component.", uses = [ref.Component("b")] }
ael.Component("b") { title = "B", statement = "IO component." }
ael.Operation(ref.Component("b"), "write") { title = "Write", statement = "Performs IO.", effects = ["io"] }
ael.Operation(ref.Component("a"), "pure") {
    title = "Pure"
    statement = "Forbids IO transitively."
    effects = ael.EffectSpec { forbids = ["io"] }
    calls = [ref.Component("b").operation("write")]
}
