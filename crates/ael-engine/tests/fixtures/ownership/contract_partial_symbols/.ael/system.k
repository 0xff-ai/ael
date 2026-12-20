import ael
import ael.impl
import ael.ref

ael.Component("auth") { title = "Auth", statement = "Authentication." }
impl.Bind(ref.component("auth")) {
    code = [impl.symbol("claimed", file = "src/shared.ts", purpose = "Claims one symbol.")]
}
