import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Core", statement = "Core module." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
