import ael
import ael.impl
import ael.ref


ael.Component("core") {
    title = "Core"
    statement = "Core module."
}
ael.Requirement("req_alpha") {
    title = "Alpha works"
    statement = "Alpha returns one."
}
ael.Invariant("inv_core") {
    title = "Core invariant"
    statement = "Core stays safe."
    scope = [ref.component("core")]
}
ael.Operation(ref.component("core"), "alpha") {
    title = "Alpha"
    statement = "Returns one."
    satisfies = [ref.requirement("req_alpha")]
    preserves = [ref.invariant("inv_core")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.requirement("req_alpha")) { verifiers = [impl.symbol("test_alpha")] }
impl.Bind(ref.invariant("inv_core")) { verifiers = [impl.symbol("test_alpha")] }
impl.Bind(ref.component("core").operation("alpha")) {
    code = [impl.symbol("alpha", file = "src/lib.rs")]
    verifiers = [impl.symbol("test_alpha")]
}
