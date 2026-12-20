import ael
import ael.impl
import ael.ref

ael.Component("gateway") {
    title = "Gateway", statement = "Serve HTTP.",
    forbids = [ref.component("secret")]
}
ael.Component("auth") {
    title = "Auth", statement = "Authenticate callers.",
    forbids = [ref.component("secret")]
}
ael.Component("secret") { title = "Secret", statement = "Private data." }
ael.Decision("gateway_choice") {
    title = "Gateway choice", statement = "Gateway owns routing.",
    rationale = "Keep middleware thin.",
    affects = [ref.component("gateway")]
}
ael.Decision("auth_choice") {
    title = "Auth choice", statement = "Auth owns verification.",
    rationale = "Keep tokens isolated.",
    affects = [ref.component("auth")]
}
impl.Bind(ref.component("gateway")) { code = [impl.glob("src/server/**")] }
impl.Bind(ref.component("auth")) {
    code = [impl.symbol("verify_jwt", file = "src/server/middleware.ts", purpose = "Verifies bearer tokens.")]
}
impl.Bind(ref.component("secret")) { code = [impl.glob("src/secret/**")] }
