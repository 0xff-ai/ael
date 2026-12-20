import ael
import ael.impl
import ael.ref

ael.Component("db") { title = "DB", statement = "Database component." }
ael.Component("caller") {
    title = "Caller"
    statement = "Uses forbidden database."
    uses = [ref.component("db")]
    forbids = [ref.component("db")]
}
