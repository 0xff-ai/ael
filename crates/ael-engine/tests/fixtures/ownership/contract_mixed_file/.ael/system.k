import ael
import ael.impl
import ael.ref

ael.Component("gateway") {
    title = "Gateway", statement = "Serve HTTP.",
    forbids = [ref.Component("secret")]
}
ael.Component("auth") {
    title = "Auth", statement = "Authenticate callers.",
    forbids = [ref.Component("secret")]
}
ael.Component("secret") { title = "Secret", statement = "Private data." }
ael.Decision("gateway_choice") {
    title = "Gateway choice", statement = "Gateway owns routing.",
    rationale = "Keep middleware thin.",
    affects = [ref.Component("gateway")]
}
ael.Decision("auth_choice") {
    title = "Auth choice", statement = "Auth owns verification.",
    rationale = "Keep tokens isolated.",
    affects = [ref.Component("auth")]
}
impl.Bind(ref.Component("gateway")) { code = [impl.Glob("src/server/**")] }
impl.Bind(ref.Component("auth")) {
    code = [impl.Symbol("verify_jwt") {purpose = "Verifies bearer tokens."}]
}
impl.Bind(ref.Component("secret")) { code = [impl.Glob("src/secret/**")] }
