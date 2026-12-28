import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Core", statement = "Core component." }
ael.Config(ref.component("core"), "sync_mode") {
    title = "Sync", statement = "Synchronization mode."
    values = ["strict", "relaxed"]
    default = "strict"
    set_at = "boot"
}
ael.Operation(ref.component("core"), "leaf") {
    title = "Leaf", statement = "Leaf operation."
    effects = ["blocking"]
    when = [ael.ConfigGate { config = ref.component("core").config("sync_mode"), any_of = ["strict"] }]
}
ael.Operation(ref.component("core"), "entry") {
    title = "Entry", statement = "Entry operation."
    calls = [ref.component("core").operation("leaf")]
    effects = ["allocates"]
}
ael.Invariant("durability") {
    title = "Durability", statement = "Ledger writes must flush before ack."
    category = "safety"
    scope = [ref.component("core").operation("leaf")]
}
