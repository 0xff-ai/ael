import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Fixture", statement = "Core service." }
ael.Invariant("durable") {
    category = "safety"
    title = "Fixture", statement = "Committed state survives crash."
    scope = [ref.component("core")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.invariant("durable")) {
    verifiers = [impl.symbol("test_durable")]
}
