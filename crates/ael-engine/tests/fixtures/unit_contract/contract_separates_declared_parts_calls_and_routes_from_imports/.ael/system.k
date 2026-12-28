import ael
import ael.impl
import ael.ref


ael.Interface("jobs") { title = "Jobs API", statement = "Stores jobs.", mechanism = "api" }
ael.Component("storage") {
    title = "Storage", statement = "Owns durable journal."
    implements = [ref.interface("jobs")]
}
impl.Bind(ref.component("storage")) { code = [impl.glob("src/storage.rs")] }
ael.State(ref.component("storage"), "journal") { title = "Journal", form = "log", access = "shared_read", statement = "Durable log." }
ael.Config(ref.component("storage"), "retention") { title = "Retention", statement = "Keep window." }
ael.Operation(ref.component("storage"), "put") { title = "Put", statement = "Append one job." }
ael.Operation(ref.component("storage"), "list") { title = "List", statement = "List jobs." }
impl.Bind(ref.component("storage").operation("put")) { code = [impl.symbol("put")] }
impl.Bind(ref.component("storage").operation("list")) { code = [impl.symbol("list")] }

ael.Measure("memory_allowance") {
    title = "Memory allowance", statement = "Reported usage above limit.", unit = "bytes"
    scope = [ref.component("api")]
}
ael.Invariant("bounded_memory") {
    title = "Bounded memory", statement = "Accepted writes stay within one allowance of the limit."
    description = "Applies only while eviction is enabled."
    scope = [ref.component("api")]
    bounds = [ael.Bound {
        measure = ref.measure("memory_allowance")
        op = "<="
        limit = 4096
        workload = "fill to limit plus 100 KiB while evicting"
    }]
}
ael.Component("api") {
    title = "API", statement = "Accepts jobs."
    preserves = [ref.invariant("bounded_memory")]
    uses = [ael.Use(ref.component("storage")) {
        via = [ref.interface("jobs")]
        parts = [
            ref.component("storage").config("retention"),
            ref.component("storage").state("journal"),
            ref.component("storage").operation("list"),
        ]
    }]
}
impl.Bind(ref.component("api")) { code = [impl.glob("src/api.rs")] }
ael.Operation(ref.component("api"), "submit") {
    title = "Submit", statement = "Submit a job."
    calls = [ref.component("storage").operation("put")]
}
impl.Bind(ref.component("api").operation("submit")) { code = [impl.symbol("submit")] }
