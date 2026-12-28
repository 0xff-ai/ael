import ael
import ael.impl
import ael.ref
ael.Component("fixture") { title = "Fixture", statement = "Runs ticks." }
ael.Operation(ref.component("fixture"), "tick") { title = "Tick", statement = "Run a tick." }
impl.Bind(ref.component("fixture")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("fixture").operation("tick")) {
    code = [impl.file("src/lib.rs", purpose = "Whole-file tick entrypoint.")]
}

ael.Invariant("once") {
    category = "safety", title = "Once", statement = "Never duplicate ticks."
    scope = [ref.component("fixture")]
}
impl.Bind(ref.component("fixture").operation("tick")) {
    verifiers = [impl.file("tests/tick.rs", purpose = "Exercises tick.")]
}
impl.Bind(ref.invariant("once")) {
    verifiers = [impl.file("tests/tick.rs", purpose = "Checks timing.")]
}