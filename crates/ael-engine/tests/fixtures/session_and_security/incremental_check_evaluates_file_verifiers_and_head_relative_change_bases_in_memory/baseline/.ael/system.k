import ael
import ael.impl
import ael.ref


ael.Component("legacy") { title = "Fixture", statement = "Legacy API.", external = True }
ael.Component("core") {
    title = "Fixture", statement = "Core."
    preserves = [ref.invariant("proof_intact"), ref.invariant("missing_doc")]
    uses = [ref.component("legacy")]
}
ael.Invariant("proof_intact") {
    category = "safety", title = "Proof", statement = "Proof file stays pinned."
    scope = [ref.component("core")]
}
ael.Invariant("missing_doc") {
    category = "safety", title = "Missing", statement = "Pre-existing missing verifier."
    scope = [ref.component("core")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.invariant("proof_intact")) { verifiers = [impl.file("proofs/invariant.txt")] }

impl.Bind(ref.invariant("missing_doc")) { verifiers = [impl.file("proofs/absent.txt")] }
