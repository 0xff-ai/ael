import ael
import ael.impl
import ael.ref
ael.Component("fixture") { title = "Fixture", statement = "Portable fixture." }
impl.Bind(ref.component("fixture")) { code = [impl.glob("src/**")] }
