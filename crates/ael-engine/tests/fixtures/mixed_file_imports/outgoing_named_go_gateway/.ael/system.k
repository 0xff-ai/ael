import ael
import ael.impl
import ael.ref

ael.Component("gateway") {
    title = "Gateway", statement = "Gateway.",
    forbids = [ref.Component("secret")]
    binds = [impl.Bind {code = [impl.Glob("middleware/**")]}]
}
ael.Component("auth") {
    title = "Auth", statement = "Auth.",
    forbids = [ref.Component("secret")]
    binds = [impl.Bind {code = [impl.Symbol("VerifyJWT")]}]
}
ael.Component("secret") {
    title = "Secret"
    statement = "Secret."
    binds = [impl.Bind {code = [impl.Glob("secret/**")]}]
}
