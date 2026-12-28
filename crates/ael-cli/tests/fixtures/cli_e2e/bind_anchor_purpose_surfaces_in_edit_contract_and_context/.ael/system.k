import ael
import ael.impl
import ael.ref

ael.Component("fixture") {
    title = "Fixture"
    statement = "Runs the core tick loop."
}
ael.Invariant("tick_sound") {
    title = "Tick sound"
    category = "safety"
    statement = "Tick guard holds."
    scope = [ref.component("fixture")]
}
ael.Operation(ref.component("fixture"), "tick") {
    title = "Tick"
    statement = "Advances one step."
    preserves = [ref.invariant("tick_sound")]
}
impl.Bind(ref.component("fixture")) {
    code = [impl.glob("src/lib.rs", purpose = "Entrypoint and tick assertions."), impl.symbol("assert_tick", "src/lib.rs", purpose = "Cross-checks tick state in debug builds.")]
}
impl.Bind(ref.component("fixture").operation("tick")) {
    code = [impl.symbol("tick", "src/lib.rs", purpose = "Primary public tick entrypoint.")]
}
impl.Bind(ref.invariant("tick_sound")) {
    verifiers = [impl.symbol("checks_tick", "src/lib.rs", purpose = "Regression test for tick safety.")]
}
