import ael
import ael.impl
import ael.ref

ael.Component("legacy") { title = "Legacy", statement = "Legacy services." }
ael.Component("caller") {
    title = "Caller", statement = "Independent caller."
    forbids = [ael.Forbid(ref.component("legacy")) {
        per = [ref.constraint("standalone")]
        reason = "Keep the caller independent."
    }]
}
ael.Constraint("standalone") {
    category = "platform", title = "Standalone", statement = "Use standalone services."
    scope = [ref.component("caller")]
}
ael.Decision("isolation") {
    title = "Isolation", statement = "Keep services separate."
    rationale = "Avoid coupling."
    affects = [ref.constraint("standalone")]
}
impl.Bind(ref.component("caller")) { code = [impl.glob("caller/**")] }
impl.Bind(ref.component("legacy")) { code = [impl.glob("legacy/**")] }
