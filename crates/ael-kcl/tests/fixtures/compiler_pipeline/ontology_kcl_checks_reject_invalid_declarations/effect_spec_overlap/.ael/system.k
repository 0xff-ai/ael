import ael
import ael.ref
ael.Component("c") { title = "Fixture", statement = "C." }
ael.Operation(ref.component("c"), "op1") { title = "Fixture", statement = "Op1.", effects = { has = ["blocking"], forbids = ["blocking"] } }
