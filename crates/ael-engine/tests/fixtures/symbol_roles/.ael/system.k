import ael
import ael.impl
import ael.ref

ael.Component("app") { title = "App", statement = "Application code." }
impl.Bind(ref.component("app")) { owns = [impl.glob("src/app/**")] }
