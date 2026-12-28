import ael
import ael.impl
import ael.ref

ael.Component("fixture") { title = "Fixture", statement = "Owns the source." }
impl.Bind(ref.component("fixture")) { code = [impl.glob("src/**")] }
