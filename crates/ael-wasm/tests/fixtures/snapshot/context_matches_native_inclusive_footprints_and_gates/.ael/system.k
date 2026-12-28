import ael
import ael.ref

core = ref.component("core")
ael.Component("core") { title = "Core", statement = "Reads data." }
ael.State(core, "index") { title = "Index", statement = "Lookup keys.", form = "model" }
ael.State(core, "data") { title = "Data", statement = "Records.", form = "model" }
ael.Config(core, "mode") { title = "Mode", statement = "Select storage." }
ael.Operation(core, "lookup") {
    title = "Lookup", statement = "Find a record."
    reads = [core.state("index")]
    calls = [core.operation("fetch")]
}
ael.Operation(core, "fetch") {
    title = "Fetch", statement = "Read storage."
    reads = [core.state("data")]
    when = [ael.ConfigGate { config = core.config("mode"), any_of = ["disk"] }]
}
ael.Operation(core, "idle") { title = "Idle", statement = "Wait." }
