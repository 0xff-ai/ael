import ael
import ael.ref

ael.Component("core") {
    title = "Core", statement = "Computes values independently of the API."
    forbids = [ael.Forbid(ref.component("api")) { reason = "The core can run without the API." }]
    uses = [ael.Use(ref.component("api")) { purpose = "Calls the API." }]
    preserves = [ref.invariant("pure_core")]
}
ael.Component("api") {
    title = "API", statement = "Exposes core computations to clients."
    uses = [ael.Use(ref.component("core")) { purpose = "Delegates computations to the core." }]
}
ael.Invariant("pure_core") {
    category = "safety", title = "Pure core"
    statement = "The core computes results without calling the API."
    scope = [ref.component("core")]
}
