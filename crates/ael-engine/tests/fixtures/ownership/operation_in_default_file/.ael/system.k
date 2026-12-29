import ael
import ael.impl
import ael.ref

ael.Component("gateway") {
    title = "Gateway"
    statement = "HTTP server."
    binds = [impl.Bind {code = [impl.Glob("src/server/**")]}]
}
ael.Component("auth") {
    title = "Auth"
    statement = "Authentication."
    binds = [impl.Bind {code = [impl.Glob("src/auth/**"), impl.Symbol("verify_jwt")]}]
}
ael.Operation("verify_jwt") {
    owner = ref.Component("auth")
    title = "Verify JWT", statement = "Verify a bearer token."
    binds = [impl.Bind {code = [impl.Symbol("verify_jwt")]}]
}
