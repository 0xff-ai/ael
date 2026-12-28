import ael
import ael.impl
import ael.ref


ael.Component("a") {
    title = "A"
    statement = "Declares use of B only."
    uses = [ref.component("b")]
}
ael.Component("b") { title = "B", statement = "B module." }
ael.Component("c") { title = "C", statement = "C module." }

impl.Bind(ref.component("a")) { code = [impl.glob("src/a/**")] }
impl.Bind(ref.component("b")) { code = [impl.glob("src/b/**")] }
impl.Bind(ref.component("c")) { code = [impl.glob("src/c/**")] }
