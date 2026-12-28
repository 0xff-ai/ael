import ael
import ael.ref
ael.Component("c") { title = "Fixture", statement = "C." }
ael.State(ref.component("c"), "cache") { form = "cache", title = "Fixture", statement = "Cache." }
