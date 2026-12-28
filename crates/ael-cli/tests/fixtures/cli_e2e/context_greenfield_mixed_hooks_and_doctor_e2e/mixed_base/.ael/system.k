import ael
import ael.impl
import ael.ref
ael.Component("mux") { title = "Mux", statement = "Routes HTTP requests." }
impl.Bind(ref.component("mux")) { code = [impl.glob("src/**")] }
