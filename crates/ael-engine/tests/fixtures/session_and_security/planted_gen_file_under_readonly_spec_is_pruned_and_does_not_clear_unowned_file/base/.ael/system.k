import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core service." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/owned.rs")] }
