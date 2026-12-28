import ael
import ael.impl
import ael.ref


ael.Component("core") {
    title = "Core", statement = "Core."
    preserves = [ref.invariant("safe")]
}
ael.Operation(ref.component("core"), "run") {
    title = "Run", statement = "Run.", preserves = [ref.invariant("safe")]
}
ael.Invariant("safe") {
    category = "safety", title = "Safe", statement = "Safe.", scope = [ref.component("core")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run_task")] }
impl.Bind(ref.invariant("safe")) { verifiers = [impl.symbol("verifies_run_task")] }
