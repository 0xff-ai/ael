import ael
import ael.impl
import ael.ref


ael.Component("api") { title = "API", statement = "Serves requests." }
ael.Invariant("safe") {
    category = "safety", title = "Safe", statement = "Safe.", scope = [ref.component("api")]
}
impl.Bind(ref.invariant("safe")) { verifiers = [impl.file("proof.txt")] }
