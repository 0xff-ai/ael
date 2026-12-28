import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Invariant("safe") {
    category = "safety", title = "Fixture", statement = "Safe.", scope = [ref.component("core")]
}
impl.Bind(ref.invariant("safe")) { verifiers = [impl.file("proofs/safe.tla")] }
