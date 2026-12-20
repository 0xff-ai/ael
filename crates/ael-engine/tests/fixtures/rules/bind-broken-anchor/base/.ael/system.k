import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
impl.Bind(ref.component("a")) {
    owns = [impl.glob("src/**")]
    code = [impl.symbol("missing_fn")]
}
