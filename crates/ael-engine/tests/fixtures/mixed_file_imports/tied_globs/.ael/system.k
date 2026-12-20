import ael
import ael.impl
import ael.ref

ael.Component("a") {
    title = "A", statement = "A.",
    forbids = [ref.component("secret")]
}
ael.Component("b") {
    title = "B", statement = "B.",
    forbids = [ref.component("secret")]
}
ael.Component("secret") { title = "Secret", statement = "Secret." }
impl.Bind(ref.component("a")) { code = [impl.glob("src/shared/**")] }
impl.Bind(ref.component("b")) { code = [impl.glob("src/shared/**")] }
impl.Bind(ref.component("secret")) { code = [impl.glob("src/secret/**")] }
