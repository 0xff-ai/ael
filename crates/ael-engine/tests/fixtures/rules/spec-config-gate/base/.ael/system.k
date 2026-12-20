import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
ael.Config(ref.component("a"), "mode") {
    title = "Mode"
    statement = "Operating mode."
    values = ["on", "off"]
    default = "on"
}
ael.Constraint("c") {
    title = "C"
    statement = "Applies in an unknown mode."
    category = "policy"
    scope = [ref.component("a")]
    when = [ael.ConfigGate { config = ref.component("a").config("mode"), any_of = ["bogus"] }]
}
