import ael
import ael.impl
import ael.ref

ael.Component("gateway") { title = "Gateway", statement = "HTTP server." }
ael.Component("auth") { title = "Auth", statement = "Authentication." }
ael.Operation(ref.Component("auth"), "verify_jwt") {
    title = "Verify JWT", statement = "Verify a bearer token."
}
impl.Bind(ref.Component("gateway")) { code = [impl.Glob("src/server/**")] }
impl.Bind(ref.Component("auth")) {
    code = [impl.Glob("src/auth/**"), impl.Symbol("verify_jwt")]
}
impl.Bind(ref.Component("auth").operation("verify_jwt")) { code = [impl.Symbol("verify_jwt")] }
