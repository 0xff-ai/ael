import ael
import ael.impl
import ael.ref

ael.Component("gateway") {
    title = "Gateway", statement = "Gateway.",
    forbids = [ref.Component("secret")]
}
ael.Component("auth") {
    title = "Auth", statement = "Auth.",
    forbids = [ref.Component("secret")]
}
ael.Component("secret") { title = "Secret", statement = "Secret." }
impl.Bind(ref.Component("gateway")) { code = [impl.Glob("src/server/**")] }
impl.Bind(ref.Component("auth")) {
    code = [impl.Symbol("verify_jwt"), impl.Symbol("crate::server::middleware::auth_scope")]
}
impl.Bind(ref.Component("secret")) { code = [impl.Glob("src/secret/**")] }
