import ael
import ael.impl
import ael.ref
ael.Component("core") { title = "Mutated", statement = "Core." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
