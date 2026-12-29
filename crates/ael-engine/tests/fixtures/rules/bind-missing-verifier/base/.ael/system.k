import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component.", preserves = [ref.Invariant("safe")] }
ael.Invariant("safe") { title = "Safe", statement = "Must hold.", scope = [ref.Component("a")] }
impl.Bind(ref.Component("a")) { code = [impl.Glob("src/**")] }
impl.Bind(ref.Invariant("safe")) { verifiers = [impl.Symbol("missing_test")] }
