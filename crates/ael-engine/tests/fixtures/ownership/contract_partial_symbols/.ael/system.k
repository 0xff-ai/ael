import ael
import ael.impl
import ael.ref

ael.Component("auth") { title = "Auth", statement = "Authentication." }
impl.Bind(ref.Component("auth")) {
    code = [impl.Symbol("claimed") {purpose = "Claims one symbol."}]
}
