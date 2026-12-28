import ael
import ael.impl
import ael.ref

ael.Component("fixture") {
    title = "Fixture", statement = "Portable fixture."
    parent = ref.component("parent")
    satisfies = [ref.requirement("durable")]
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

ael.Component("parent") { title = "Parent", statement = "Parent." }
ael.Requirement("durable") { title = "Durable", statement = "Durable." }
ael.Invariant("safe") { title = "Safe", statement = "Safe.", scope = [ref.component("parent")] }
impl.Bind(ref.invariant("safe")) { gaps = [impl.Gap { reason = "Crash" }] }
impl.Bind(ref.requirement("durable")) { gaps = [impl.Gap { reason = "Recovery" }] }
impl.Bind(ref.component("fixture").operation("tick")) { verifiers = [impl.file("proof.txt")] }
