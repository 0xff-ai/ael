import ael
import ael.impl
import ael.ref
ael.Component("c") { title = "Fixture", statement = "C." }
ael.Requirement("req") { title = "Fixture", statement = "Req." }
impl.Bind(ref.requirement("req")) { code = [impl.symbol("x")] }
