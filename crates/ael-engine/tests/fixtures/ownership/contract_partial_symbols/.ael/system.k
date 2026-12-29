import ael
import ael.impl

ael.Component("auth") {
    title = "Auth"
    statement = "Authentication."
    binds = [impl.Bind {code = [impl.Symbol("claimed") {purpose = "Claims one symbol."}]}]
}
