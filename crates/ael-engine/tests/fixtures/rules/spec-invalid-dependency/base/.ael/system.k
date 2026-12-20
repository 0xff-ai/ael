import ael
import ael.impl
import ael.ref

ael.Component("b") { title = "B", statement = "Target component." }
ael.Component("a") {
    title = "A"
    statement = "Duplicate use edge."
    uses = [ref.component("b"), ref.component("b")]
}
