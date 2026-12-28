import ael
import ael.ref
import ext

ael.Component("svc") { title = "Fixture", statement = "Core service." }
ext.DomainState(ref.component("svc"), "store") { form = "store", title = "Fixture", statement = "Sharded state store." }
ext.DomainConfig(ref.component("svc"), "mode") { values = ["fast", "safe"], default = "safe", title = "Fixture", statement = "Service execution mode." }
ext.ChildOp(ref.component("svc"), "handle") {
    title = "Fixture", statement = "Handle inbound request."
    reads = [ref.component("svc").state("store")]
    when = [ael.ConfigGate { config = ref.component("svc").config("mode"), any_of = ["fast"] }]
    priority = 42
}
ael.Operation(ref.component("svc"), "caller") {
    title = "Fixture", statement = "Call handle operation."
    calls = [ref.component("svc").operation("handle")]
}
