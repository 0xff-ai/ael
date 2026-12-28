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

ael.Component("other") { title = "Other", statement = "Other." }
ael.Invariant("a") { title = "A", statement = "A.", scope = [ref.component("fixture")] }
ael.Invariant("b") { title = "B", statement = "B.", scope = [ref.component("other")] }
impl.Bind(ref.invariant("a")) { verifiers = [impl.file("proof.txt"), impl.file("proof.txt", purpose = "A")] }
impl.Bind(ref.invariant("b")) { verifiers = [impl.file("proof.txt", purpose = "B")] }
