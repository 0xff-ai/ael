import ael
import ael.impl
import ael.ref

ael.Component("gateway") { title = "Gateway", statement = "HTTP server." }
ael.Component("auth") { title = "Auth", statement = "Authentication." }
ael.Operation(ref.component("auth"), "verify_jwt") {
    title = "Verify JWT", statement = "Verify a bearer token."
}
impl.Bind(ref.component("gateway")) { code = [impl.Glob("src/server/**")] }
impl.Bind(ref.component("auth")) {
    code = [impl.Glob("src/auth/**"), impl.Symbol("verify_jwt")]
}
impl.Bind(ref.component("auth").operation("verify_jwt")) { code = [impl.Symbol("verify_jwt")] }
