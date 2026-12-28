import ael
import ael.impl
import ael.ref


ael.Component("legacy_signer") { title = "Fixture", statement = "Legacy static signing key component." }
ael.State(ref.component("legacy_signer"), "signing_key") {
    title = "Fixture", statement = "Legacy static signing key material."
    form = "store", persistence = "memory", access = "shared_read"
}
ael.Component("gateway") {
    title = "Fixture", statement = "Payment gateway handling refunds."
    forbids = [ael.Forbid(ref.component("legacy_signer")) { reason = "Static signing keys are being retired." }]
}
ael.Operation(ref.component("gateway"), "refund") {
    title = "Fixture", statement = "Processes a refund request."
    reads = [ref.component("legacy_signer").state("signing_key")]
}
impl.Bind(ref.component("legacy_signer")) { code = [impl.glob("src/legacy_signer.rs")] }
impl.Bind(ref.component("gateway")) { code = [impl.glob("src/gateway.rs")] }
