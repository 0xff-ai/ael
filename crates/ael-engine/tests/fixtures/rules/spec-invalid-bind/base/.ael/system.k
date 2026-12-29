import ael
import ael.impl
import ael.ref

ael.Extern("ext") { title = "External", statement = "Third-party service." }
impl.Bind(ref.component("ext")) { code = [impl.Glob("src/**")] }
