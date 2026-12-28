import ael
import ael.impl
import ael.ref


ael.Component("api") { title = "Fixture", statement = "API." }
impl.Bind(ref.component("api")) { code = [impl.glob("src/**")] }
