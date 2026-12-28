import ael
import ael.impl
import ael.ref


ael.Component("api") { title = "Fixture", statement = "Receives external client write requests." }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**")] }
