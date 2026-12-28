import ael
import ael.impl
import ael.ref

ael.Component("gateway") {
    title = "Gateway", statement = "Gateway.",
    forbids = [ref.Component("secret")]
    binds = [impl.Bind {code = [impl.Glob("src/server/**")]}]
}
ael.Component("auth") {
    title = "Auth", statement = "Auth.",
    forbids = [ref.Component("secret")]
    binds = [
        impl.Bind {
            code = [impl.Symbol("verify_jwt"), impl.Symbol("crate::server::middleware::auth_scope")]
        }
    ]
}
ael.Component("secret") {
    title = "Secret"
    statement = "Secret."
    binds = [impl.Bind {code = [impl.Glob("src/secret/**")]}]
}
