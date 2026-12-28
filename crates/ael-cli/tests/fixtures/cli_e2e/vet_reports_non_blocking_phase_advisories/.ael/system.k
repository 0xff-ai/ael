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

ael.State(ref.component("fixture"), "cold") {
    title = "Fixture", statement = "Cold."
    form = "model"
    phases = ["idle"]
}
ael.State(ref.component("fixture"), "cycle") {
    title = "Fixture", statement = "Cycle."
    form = "model"
    phases = ["idle", "active", "isolated"]
    transitions = [ael.Transition { from = "idle", to = "active", via = [ref.component("fixture").operation("tick")] }]
}
