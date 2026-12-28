import ael
import ael.impl
import ael.ref


ael.Component("api") { title = "Fixture", statement = "API." }
impl.Bind(ref.component("api")) { code = [impl.glob("src/**")] }
ael.Operation(ref.component("api"), "serve") { title = "Fixture", statement = "Serve." }
impl.Bind(ref.component("api").operation("serve")) {
    code = [impl.symbol("serve")]
    verifiers = [impl.file("proofs/api.tla")]
}
