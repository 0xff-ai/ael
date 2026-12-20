import ael
import ael.impl
import ael.ref

ael.Component("gateway") { title = "Gateway", statement = "HTTP server." }
ael.Component("auth") { title = "Auth", statement = "Authentication." }
ael.Operation(ref.component("auth"), "verify_jwt") {
    title = "Verify JWT", statement = "Verify a bearer token."
}
impl.Bind(ref.component("gateway")) { code = [impl.glob("src/server/**")] }
impl.Bind(ref.component("auth")) {
    code = [impl.glob("src/auth/**"), impl.symbol("verify_jwt", file = "src/server/middleware.ts")]
}
impl.Bind(ref.component("auth").operation("verify_jwt")) { code = [impl.symbol("verify_jwt")] }
