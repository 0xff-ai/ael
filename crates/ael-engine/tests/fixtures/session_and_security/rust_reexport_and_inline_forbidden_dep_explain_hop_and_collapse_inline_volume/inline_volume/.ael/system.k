import ael
import ael.impl
import ael.ref


ael.Component("root") {
    title = "Fixture", statement = "Crate root."
    uses = [ref.component("journal"), ref.component("tx")]
}
ael.Component("tx") { title = "Fixture", statement = "Transaction engine." }
ael.Component("journal") { title = "Fixture", statement = "WAL journal.", forbids = [ref.component("tx")] }
impl.Bind(ref.component("root")) { code = [impl.glob("src/lib.rs")] }
impl.Bind(ref.component("tx")) { code = [impl.glob("src/tx/**")] }
impl.Bind(ref.component("journal")) { code = [impl.glob("src/journal/**")] }
