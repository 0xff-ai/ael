import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "guard_a") { title = "Fixture", statement = "Guard." }
ael.Flow("guarded_flow") {
    mode = "pipeline", title = "Fixture", statement = "Guarded."
    steps = [ref.component("core").operation("guard_a")]
}
ael.Invariant("gate_inv") {
    title = "Fixture", statement = "Gate.", scope = [ref.flow("guarded_flow")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.invariant("gate_inv")) { verifiers = [impl.label("safety_gate")] }
