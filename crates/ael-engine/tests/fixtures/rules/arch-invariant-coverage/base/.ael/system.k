import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
ael.Invariant("safe") {
    title = "Safe"
    statement = "Unclaimed invariant."
    category = "consistency"
    scope = [ref.component("a")]
}
