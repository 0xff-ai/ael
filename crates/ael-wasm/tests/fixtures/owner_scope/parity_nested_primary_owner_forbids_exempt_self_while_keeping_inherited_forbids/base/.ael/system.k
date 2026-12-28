import ael
import ael.impl
import ael.ref

ael.Component("modules") {
    title = "Modules", statement = "Optional features."
    forbids = [ref.component("vault"), ref.component("external")]
}
ael.Component("vault") {
    title = "Vault", statement = "Holds credentials."
    parent = ref.component("modules")
}
ael.Component("external") { title = "External", statement = "External dependency.", external = True }
impl.Bind(ref.component("modules")) { code = [impl.glob("src/modules/**")] }
impl.Bind(ref.component("vault")) { code = [impl.glob("src/modules/vault/**")] }
ael.Operation(ref.component("vault"), "read") { title = "Read", statement = "Read key." }
impl.Bind(ref.component("vault").operation("read")) {
    code = [impl.file("src/modules/vault/config.rs")]
}
