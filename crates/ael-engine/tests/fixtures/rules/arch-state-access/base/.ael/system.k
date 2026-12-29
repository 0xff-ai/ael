import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Reader component." }
ael.Component("b") { title = "B", statement = "Owner component." }
ael.State(ref.component("b"), "store") {
    title = "Store"
    statement = "Private state."
    guarantees = {
        durability = "None. Lost when the process exits."
        isolation = "Readers see only complete updates."
    }
    access = "owner_only"
}
ael.Operation(ref.component("a"), "read") {
    title = "Read"
    statement = "Reads private foreign state."
    reads = [ref.component("b").state("store")]
}
