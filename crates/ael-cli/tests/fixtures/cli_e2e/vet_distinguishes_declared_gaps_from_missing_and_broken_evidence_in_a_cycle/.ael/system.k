
import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "A.", uses = [ref.component("b")] }
ael.Component("b") { title = "B", statement = "B.", uses = [ref.component("a")] }
impl.Bind(ref.component("a")) { code = [impl.glob("src/a/**")] }
impl.Bind(ref.component("b")) { code = [impl.glob("src/b/**")] }
ael.Operation(ref.component("a"), "tick") { title = "Tick", statement = "Tick." }
ael.State(ref.component("a"), "dead_state") {
    title = "Dead", statement = "Dead.", form = "model", phases = ["ready", "done"]
}
ael.Invariant("no_evidence") { title = "I", statement = "I.", scope = [ref.component("a")] }
ael.Invariant("broken_verifier") { title = "B", statement = "B.", scope = [ref.component("b")] }
impl.Bind(ref.invariant("broken_verifier")) { verifiers = [impl.symbol("missing")] }
impl.Bind(ref.component("a").operation("tick")) { gaps = [impl.Gap { reason = "Crash recovery" }] }
