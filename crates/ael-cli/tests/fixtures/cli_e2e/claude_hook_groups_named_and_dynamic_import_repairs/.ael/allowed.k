import ael
import ael.impl
import ael.ref

ael.Component("allowed") { title = "Fixture", statement = "Permitted services." }
impl.Bind(ref.component("allowed")) { code = [impl.glob("src/allowed/**")] }
