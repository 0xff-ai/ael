import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Caller", statement = "Caller.",
    forbids = [ref.Component("auth"), ref.Component("gateway")]
    binds = [impl.Bind {code = [impl.Glob("cmd/**")]}]
}
ael.Component("gateway") {
    title = "Gateway"
    statement = "Gateway."
    binds = [impl.Bind {code = [impl.Glob("middleware/**")]}]
}
ael.Component("auth") {
    title = "Auth"
    statement = "Auth."
    binds = [impl.Bind {code = [impl.Symbol("VerifyJWT")]}]
}
