import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core.", preserves = [ref.invariant("check")] }
ael.Invariant("check") { category = "safety", title = "Fixture", statement = "Guarded.", scope = [ref.component("core")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**"), impl.symbol("run")] }
impl.Bind(ref.invariant("check")) { verifiers = [impl.label("guard")] }
