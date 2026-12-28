import ael
import ael.impl
import ael.ref

ael.Component("fixture") {
    title = "Fixture", statement = "Fixture component."
    preserves = [ref.invariant("monotonic")]
}
ael.Operation(ref.component("fixture"), "tick") { title = "Fixture", statement = "Advance clock." }
ael.Invariant("monotonic") {
    category = "safety"
    title = "Fixture", statement = "Clock strictly advances on every tick."
    scope = [ref.component("fixture")]
}
impl.Bind(ref.component("fixture")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("fixture").operation("tick")) {
    code = [impl.symbol("tick", file = "src/lib.rs")]
}
impl.Bind(ref.invariant("monotonic")) { verifiers = [impl.file("src/lib.rs")] }
