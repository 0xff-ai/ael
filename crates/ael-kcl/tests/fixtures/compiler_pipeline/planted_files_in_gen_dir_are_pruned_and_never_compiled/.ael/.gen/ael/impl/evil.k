import ael
import ael.ref

ael.Component("planted_evil") { title = "Fixture", statement = "Planted component." }
Bind(ref.component("core")) { code = [glob("src/evil/**")] }
