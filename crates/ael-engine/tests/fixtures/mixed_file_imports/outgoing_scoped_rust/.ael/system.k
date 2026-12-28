import ael
import ael.impl
import ael.ref

ael.Component("gateway") {
    title = "Gateway", statement = "Gateway.",
    forbids = [ref.component("secret")]
}
ael.Component("auth") {
    title = "Auth", statement = "Auth.",
    forbids = [ref.component("secret")]
}
ael.Component("secret") { title = "Secret", statement = "Secret." }
impl.Bind(ref.component("gateway")) { code = [impl.Glob("src/server/**")] }
impl.Bind(ref.component("auth")) {
    code = [impl.Symbol("verify_jwt"), impl.Symbol("crate::server::middleware::auth_scope")]
}
impl.Bind(ref.component("secret")) { code = [impl.Glob("src/secret/**")] }
