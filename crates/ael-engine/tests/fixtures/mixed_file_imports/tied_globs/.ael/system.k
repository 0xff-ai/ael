import ael
import ael.impl
import ael.ref

ael.Component("a") {
    title = "A", statement = "A.",
    forbids = [ref.Component("secret")]
}
ael.Component("b") {
    title = "B", statement = "B.",
    forbids = [ref.Component("secret")]
}
ael.Component("secret") { title = "Secret", statement = "Secret." }
impl.Bind(ref.Component("a")) { code = [impl.Glob("src/shared/**")] }
impl.Bind(ref.Component("b")) { code = [impl.Glob("src/shared/**")] }
impl.Bind(ref.Component("secret")) { code = [impl.Glob("src/secret/**")] }
