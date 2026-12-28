import ael
import ael.impl
import ael.ref


ael.Component("root") { title = "Fixture", statement = "Crate root." }
ael.Component("private") { title = "Fixture", statement = "Private API." }
ael.Component("caller") { title = "Fixture", statement = "Caller.", forbids = [ref.component("private")] }
impl.Bind(ref.component("root")) { code = [impl.glob("src/lib.rs")] }
impl.Bind(ref.component("caller")) { code = [impl.glob("src/caller.rs")] }
impl.Bind(ref.component("private")) { code = [impl.glob("src/private.rs")] }
