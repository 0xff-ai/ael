import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Pure component.", uses = [ref.Component("b")] }
ael.Component("b") { title = "B", statement = "IO component." }
ael.Operation("write") { owner = ref.Component("b"), title = "Write", statement = "Performs IO.", effects = ["io"] }
ael.Operation("pure") {
    owner = ref.Component("a")
    title = "Pure"
    statement = "Forbids IO transitively."
    effects = ael.EffectSpec { forbids = ["io"] }
    calls = [ref.Operation("write")]
}
