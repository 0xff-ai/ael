import ael
import ael.impl
import ael.ref

import ext.ops

ael.Component("core") {
    title = "Fixture", statement = "Core engine."
    preserves = [ref.invariant("no_blocking")]
}
ops.GuardedOp(ref.component("core"), "hot_path") {
    title = "Fixture", statement = "Hot request path."
    sla_tier = "tier0"
    effects = { forbids = ["blocking"] }
}
ael.Invariant("no_blocking") {
    category = "safety"
    title = "Fixture", statement = "Hot path must never block."
    scope = [ref.component("core")]
}
impl.Bind(ref.component("core")) {
    code = [impl.glob("src/**")] + [impl.symbol("h${i}", file = "src/other.rs") for i in range(1, 8)]
}
impl.Bind(ref.component("core").operation("hot_path")) {
    code = [impl.symbol("hot_fn", file = "src/hot.rs")]
}
impl.Bind(ref.invariant("no_blocking")) {
    verifiers = [impl.symbol("test_no_blocking")]
}

ael.Flow("hot_loop") {
    mode = "loop"
    title = "Fixture", statement = "Latency-critical loop."
    steps = [ref.component("core").operation("hot_path")]
    effects = ael.EffectSpec { forbids = ["io"] }
}
