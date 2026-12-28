import ael
import ael.impl
import ael.ref

ael.Interface("store") { title = "Store", statement = "Write records.", mechanism = "api" }
ael.Component("storage") { title = "Storage", statement = "Store records.", implements = [ref.interface("store")] }
ael.Component("api") {
    title = "API", statement = "Handle requests."
    uses = [ael.Use(ref.component("storage")) { via = [ref.interface("store")], parts = [ref.component("storage").operation("list")] }]
}
impl.Bind(ref.component("storage")) { code = [impl.glob("src/storage.rs")] }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api.rs")] }
ael.Operation(ref.component("storage"), "persist") { title = "Persist", statement = "Write." }
ael.Operation(ref.component("storage"), "list") { title = "List", statement = "Read." }
ael.Operation(ref.component("api"), "handle") {
    title = "Handle", statement = "Accept requests."
    calls = [ref.component("storage").operation("persist")], preserves = [ref.invariant("latency")]
    rationale = "Clients time out."
}
impl.Bind(ref.component("api").operation("handle")) { code = [impl.symbol("handle")] }
ael.Config(ref.component("api"), "mode") { title = "Mode", statement = "Delivery mode.", values = ["sync", "async"] }
ael.Assumption("local") { title = "Local", statement = "Storage is local.", if_broken = "Remote writes may stall." }
ael.Measure("lag") { title = "Lag", statement = "Write delay.", unit = "ms", scope = [ref.component("api")] }
ael.Constraint("local_storage") {
    title = "Storage location", category = "platform", statement = "Use local storage."
    description = "Except during migration."
    scope = [ref.component("storage")]
    when = [ael.ConfigGate { config = ref.component("api").config("mode"), any_of = ["sync"] }]
    rationale = "Network partitions interrupt writes."
}
ael.Invariant("latency") {
    title = "Latency", statement = "Bound write delay."
    description = "Excludes recovery."
    scope = [ref.component("api"), ref.component("storage")]
    when = [ael.ConfigGate { config = ref.component("api").config("mode"), any_of = ["sync"] }]
    assumes = [ref.assumption("local")]
    bounds = [ael.Bound { measure = ref.measure("lag"), op = "<=", limit = 20, workload = "single writer" }]
}
