import ael
import ael.impl
import ael.ref


ael.Component("caller") { title = "Fixture", statement = "Caller.", forbids = [ref.component("private")] }
ael.Component("private") { title = "Fixture", statement = "Private." }
impl.Bind(ref.component("caller")) { code = [impl.glob("caller/**")] }
impl.Bind(ref.component("private")) { code = [impl.glob("private/**")] }
