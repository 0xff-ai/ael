import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Caller", statement = "Caller.",
    forbids = [ref.Component("auth"), ref.Component("gateway")]
}
ael.Component("gateway") { title = "Gateway", statement = "Gateway." }
ael.Component("auth") { title = "Auth", statement = "Auth." }
impl.Bind(ref.Component("caller")) { code = [impl.Glob("src/caller/**")] }
impl.Bind(ref.Component("gateway")) { code = [impl.Glob("src/server/**")] }
impl.Bind(ref.Component("auth")) {
    code = [impl.Symbol("verify_jwt")]
}
