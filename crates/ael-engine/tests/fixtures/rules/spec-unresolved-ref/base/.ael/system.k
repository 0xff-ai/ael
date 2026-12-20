import ael
import ael.impl
import ael.ref

ael.Component("a") {
    title = "A"
    statement = "Calls a missing component."
    uses = [ref.component("missing")]
}
