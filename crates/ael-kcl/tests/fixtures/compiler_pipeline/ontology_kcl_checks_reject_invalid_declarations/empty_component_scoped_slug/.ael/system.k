import ael
import ael.ref
ael.Component("c") { title = "Fixture", statement = "C." }
ael.State(ref.component("c"), "") { form = "store", title = "Fixture", statement = "Empty slug" }
