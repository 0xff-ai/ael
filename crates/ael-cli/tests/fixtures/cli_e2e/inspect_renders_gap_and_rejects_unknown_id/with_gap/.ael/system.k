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

ael.Invariant("safe") { title = "Safe", statement = "Safe.", scope = [ref.component("fixture")] }
impl.Bind(ref.invariant("safe")) { gaps = [impl.Gap { reason = "Needs fault injection" }] }
