import ael
import ael.ref
import ael.impl

ael.Component("core") { title = "Core", statement = "Runs jobs." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
