import ael
import ael.impl
import ael.ref

ael.Component("app") { title = "Fixture", statement = "Application." }
ael.Component("legacy") { title = "Fixture", statement = "Legacy services." }
ael.Component("caller") {
    parent = ref.component("app")
    title = "Fixture", statement = "Independent caller."
    forbids = [ael.Forbid(ref.component("legacy")) {
        per = [ref.constraint("standalone")]
        reason = "Keep the caller independent."
    }]
}
ael.Constraint("standalone") {
    category = "platform"
    title = "Fixture", statement = "Use standalone services."
    scope = [ref.component("caller")]
}
impl.Bind(ref.component("caller")) { code = [impl.glob("src/caller/**")] }
impl.Bind(ref.component("legacy")) { code = [impl.glob("src/legacy/**")] }
