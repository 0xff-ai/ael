import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
impl.Bind(ref.component("a")) {
    code = [impl.glob("src/**"), impl.symbol("missing_fn")]
}
