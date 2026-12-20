import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component.", preserves = [ref.invariant("safe")] }
ael.Invariant("safe") { title = "Safe", statement = "Must hold.", scope = [ref.component("a")] }
impl.Bind(ref.component("a")) { owns = [impl.glob("src/**")] }
impl.Bind(ref.invariant("safe")) { verified_by = [impl.symbol("missing_test")] }
