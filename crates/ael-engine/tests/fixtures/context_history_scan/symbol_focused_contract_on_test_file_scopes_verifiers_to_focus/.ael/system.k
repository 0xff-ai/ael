import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Core", statement = "Core." }
ael.Invariant("inv_a") { category = "safety", title = "A", statement = "A.", scope = [ref.component("core")] }
ael.Invariant("inv_b") { category = "safety", title = "B", statement = "B.", scope = [ref.component("core")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.invariant("inv_a")) { verifiers = [impl.symbol("test_a")] }
impl.Bind(ref.invariant("inv_b")) { verifiers = [impl.symbol("test_b")] }
