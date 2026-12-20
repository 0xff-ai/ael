import ael
import ael.impl
import ael.ref

ael.Component("ext") { title = "External", statement = "Third-party service.", external = True }
impl.Bind(ref.component("ext")) { code = [impl.glob("src/**")] }
