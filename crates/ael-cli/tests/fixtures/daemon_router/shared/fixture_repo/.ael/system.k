import ael
import ael.impl
import ael.ref

ael.Component("fixture") { title = "Fixture", statement = "Fixture." }
ael.Operation(ref.component("fixture"), "tick") { title = "Fixture", statement = "Tick." }
impl.Bind(ref.component("fixture")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("fixture").operation("tick")) { code = [impl.symbol("tick", file = "src/lib.rs")] }
