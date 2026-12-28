import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Core"
    statement = "Core domain logic."
    forbids = [ref.component("web")]
}

ael.Component("web") {
    title = "Web"
    statement = "HTTP surface."
    uses = [ref.component("core")]
}

ael.Invariant("no_cycles") {
    title = "No cycles"
    category = "safety"
    statement = "Core never depends on Web."
    scope = [ref.component("core")]
}

ael.Decision("dec_split") {
    title = "Split core and web"
    statement = "Keep core independent of HTTP."
    rationale = "Enables browser WASM compilation."
    affects = [ref.component("core")]
    rejected_alternatives = {"monolith": "Pulls HTTP into WASM."}
}

impl.Bind(ref.component("core")) {
    code = [impl.glob("src/core/**"), impl.file("src/core/lib.rs")]
}
