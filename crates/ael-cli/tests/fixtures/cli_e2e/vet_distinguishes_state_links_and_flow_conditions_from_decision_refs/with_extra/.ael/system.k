import ael
import ael.impl
import ael.ref

ael.Component("fixture") {
    title = "Fixture", statement = "Portable fixture."
}

ael.Operation(ref.component("fixture"), "tick") {
    title = "Fixture", statement = "Run fixture tick."
}

impl.Bind(ref.component("fixture")) {
    code = [impl.glob("src/**")]
}

impl.Bind(ref.component("fixture").operation("tick")) {
    code = [
        impl.file("src/lib.rs")
        impl.symbol("tick", file = "src/lib.rs")
    ]
}

ael.Component("quiet") { title = "Quiet", statement = "No operations." }
ael.State(ref.component("quiet"), "idle") { title = "Idle", statement = "Idle.", form = "model" }
ael.State(ref.component("fixture"), "free") { title = "Free", statement = "Free.", form = "model" }
ael.State(ref.component("fixture"), "source") { title = "Source", statement = "Source.", form = "model" }
ael.State(ref.component("fixture"), "derived") {
    title = "Derived", statement = "Derived.", form = "model"
    derived_from = ref.component("fixture").state("source")
}
ael.Config(ref.component("fixture"), "active") { title = "A", statement = "A.", set_at = "boot" }
ael.Config(ref.component("fixture"), "unused") { title = "U", statement = "U.", set_at = "boot" }
ael.Flow("run") {
    title = "Run", statement = "Run.", mode = "pipeline"
    steps = [ref.component("fixture").operation("tick")]
    when = [ael.ConfigGate { config = ref.component("fixture").config("active"), any_of = ["yes"] }]
}
ael.Decision("choice") {
    title = "Choice", statement = "Choice.", rationale = "For testing."
    affects = [ref.component("fixture").config("unused")]
}
