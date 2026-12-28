import ael
import ael.impl
import ael.ref

ael.Component("fixture") {
    title = "Fixture", statement = "Portable fixture."
    preserves = [ref.invariant("verified")]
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
        impl.symbol("ticks", file = "src/lib.rs")
    ]
}

ael.Component("other") { title = "Fixture", statement = "Other." }
impl.Bind(ref.component("other")) { code = [impl.glob("other/**")] }
ael.Invariant("verified") {
    title = "Fixture", statement = "Verified."
    scope = [ref.component("fixture")]
}
impl.Bind(ref.invariant("verified")) {
    verifiers = [
        impl.symbol("verifys")
        impl.symbol("scenario", file="tests/scenario.tcl")
        impl.file("other/verfy.rs")
    ]
}
