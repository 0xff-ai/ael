import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Caller", statement = "Caller.",
    forbids = [ref.component("auth"), ref.component("gateway")]
}
ael.Component("gateway") { title = "Gateway", statement = "Gateway." }
ael.Component("auth") { title = "Auth", statement = "Auth." }
impl.Bind(ref.component("caller")) { code = [impl.Glob("cmd/**")] }
impl.Bind(ref.component("gateway")) { code = [impl.Glob("middleware/**")] }
impl.Bind(ref.component("auth")) {
    code = [impl.Symbol("VerifyJWT")]
}
