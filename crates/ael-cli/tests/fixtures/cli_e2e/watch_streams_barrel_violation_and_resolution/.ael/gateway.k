import ael
import ael.impl
import ael.ref

ael.Component("gateway") { title = "Fixture", statement = "Legacy gateway." }
impl.Bind(ref.component("gateway")) { code = [impl.glob("src/gateway/**")] }
