import ael
import ael.impl
import ael.ref


ael.Component("api") {
    title = "API\nGateway"
    statement = "Handles incoming requests."
    uses = [ref.component("store")]
}
ael.Component("store") {
    title = "Storage engine."
    statement = "Storage engine."
}
ael.Interface("wire") {
    title = "Wire protocol"
    statement = "Binary request framing."
    mechanism = "wire"
    description = "Length-prefixed frames."
}
ael.State(ref.component("store"), "cache") {
    title = "Entry cache"
    statement = "Caches hot records in memory."
    form = "cache"
    invalidation = "Evicts entries on write."
}
ael.Operation(ref.component("api"), "fetch") {
    title = "Fetch record"
    statement = "Reads a record through the cache."
    interface = ref.interface("wire")
    reads = [ref.component("store").state("cache")]
    description = "Falls back to disk on a miss."
}
ael.Flow("serve_request") {
    title = "Serve request"
    statement = "Routes a request through cache lookup."
    mode = "pipeline"
    trigger = "Client connects."
    steps = [
        "Decode request frame."
        ael.Step(ref.component("api").operation("fetch")) { action = "Resolve record." }
    ]
}
ael.Requirement("fast_reads") {
    title = "Fast reads"
    statement = "Reads finish quickly."
}
ael.Requirement("fresh_reads") {
    title = "Fresh reads"
    statement = "Reads reflect committed writes."
}
ael.Measure("read_latency") {
    title = "Read latency"
    statement = "Time spent serving a read."
    scope = [ref.component("api")]
    unit = "ms"
}
ael.Invariant("bounded_reads") {
    title = "Bounded reads"
    statement = "Reads stay within budget."
    category = "budget"
    scope = [ref.component("api")]
    bounds = [ael.Bound { measure = ref.measure("read_latency"), op = "<=", limit = 50, workload = "cold_start" }]
}
ael.Tradeoff("cache_vs_freshness") {
    title = "Cache versus freshness"
    statement = "Cache records in memory at the cost of explicit invalidation."
    rationale = "Hot keys dominate traffic."
    via = [ref.component("store").state("cache")]
    sides = [
        ael.TradeoffSide {
            item = ref.requirement("fast_reads")
            direction = "improves"
            explanation = "Avoids disk reads."
            measures = [ref.measure("read_latency")]
        }
        ael.TradeoffSide {
            item = ref.requirement("fresh_reads")
            direction = "degrades"
            explanation = "Requires invalidation on write."
        }
    ]
}
