import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core service." }
ael.Invariant("safe") { category = "safety", title = "Fixture", statement = "Safety invariant.", scope = [ref.component("core")] }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run work.", preserves = [ref.invariant("safe")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run_work")] }
impl.Bind(ref.invariant("safe")) { verifiers = [impl.symbol("test_present"), impl.symbol("test_missing")] }
