import ael
import ael.impl
import ael.ref

ael.Component("c") { title = "C", statement = "Core." }
impl.Bind(ref.Component("c")) { code = [impl.Symbol("alpha")] }
