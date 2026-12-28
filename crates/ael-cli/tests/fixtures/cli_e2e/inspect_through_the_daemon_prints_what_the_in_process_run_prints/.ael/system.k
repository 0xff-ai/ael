import ael
import ael.impl
import ael.ref

ael.Component("engine") { title = "Fixture", statement = "Core loop engine." }
impl.Bind(ref.component("engine")) { code = [impl.glob("src/engine.rs")] }
ael.Operation(ref.component("engine"), "tick") { title = "Fixture", statement = "One tick." }
impl.Bind(ref.component("engine").operation("tick")) { code = [impl.symbol("engine::tick")] }
ael.Invariant("tick_bounded") {
    category = "safety"
    title = "Fixture", statement = "A tick ends in bounded time."
    scope = [ref.component("engine").operation("tick")]
}
ael.Invariant("engine_single") {
    category = "safety"
    title = "Fixture", statement = "One engine runs per process."
    scope = [ref.component("engine")]
}
ael.Flow("hot_loop") {
    mode = "loop"
    title = "Fixture", statement = "Latency-critical main tick loop."
    steps = [ref.component("engine").operation("tick")]
    effects = ael.EffectSpec { forbids = ["io"] }
}
