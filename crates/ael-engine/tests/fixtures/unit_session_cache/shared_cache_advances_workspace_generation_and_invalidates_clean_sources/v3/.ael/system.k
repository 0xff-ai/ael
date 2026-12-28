import ael
import ael.impl
import ael.ref


ael.Component("a") { title = "A", statement = "A v3.", forbids = [ref.component("b")] }
ael.Component("b") { title = "B", statement = "B." }
impl.Bind(ref.component("a")) { code = [impl.glob("src/a.rs"), impl.file("src/lib.rs")] }
impl.Bind(ref.component("b")) { code = [impl.glob("src/b.rs")] }
