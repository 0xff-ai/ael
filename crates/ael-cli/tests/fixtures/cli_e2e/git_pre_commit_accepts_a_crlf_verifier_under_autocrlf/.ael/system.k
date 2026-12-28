import ael
import ael.impl
import ael.ref

ael.Component("app") { title = "App", statement = "App.", preserves = [ref.invariant("safe")] }
ael.Invariant("safe") {
    category = "safety", title = "Safe", statement = "Safe.", scope = [ref.component("app")]
}
impl.Bind(ref.component("app")) { code = [impl.glob("src/**")] }
impl.Bind(ref.invariant("safe")) { verifiers = [impl.file("proof.txt")] }
