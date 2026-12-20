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
impl.Bind(ref.component("gateway")) { code = [impl.glob("src/server/**")] }
impl.Bind(ref.component("auth")) {
    code = [impl.symbol("verify_jwt", file = "src/server/middleware.rs"), impl.symbol("crate::server::middleware::auth_scope", file = "src/server/middleware.rs")]
}
impl.Bind(ref.component("secret")) { code = [impl.glob("src/secret/**")] }
