import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Core", statement = "Main C sources." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
