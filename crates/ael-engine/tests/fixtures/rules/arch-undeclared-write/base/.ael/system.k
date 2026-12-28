import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Owner component." }
ael.State("log") {
    owner = ref.Component("a")
    title = "Log"
    statement = "Entries in append order."
    guarantees = {
        durability = "None. Lost when the process exits."
        isolation = "Readers see only complete entries."
    }
    phases = [ael.Phase("open"), ael.Phase("sealed")]
    transitions = [ael.Transition { from = ref.Phase("open"), to = ref.Phase("sealed"), via = [ref.Operation("seal")] }]
}
ael.Operation("seal") {
    owner = ref.Component("a")
    title = "Seal"
    statement = "Stops accepting entries."
    reads = [ref.State("log")]
}
