import ael
import ael.impl
import ael.ref


ael.Constraint("portable_core") {
    category = "platform", title = "Fixture", statement = "The core uses only portable types."
    scope = [ref.component("middleware")]
}
ael.Requirement("cheap_storage") { title = "Fixture", statement = "Adapters store records cheaply." }
ael.Component("middleware") {
    title = "Fixture", statement = "Portable middleware.", forbids = [ref.component("adapter")]
}
ael.Component("adapter") { title = "Fixture", statement = "Platform adapter." }
ael.Decision("adapter_boundary") {
    title = "Fixture", statement = "Host types stay in adapters.", rationale = "Runs on every host."
    motivated_by = [ref.constraint("portable_core")], affects = [ref.component("adapter")]
}
ael.Decision("adapter_storage") {
    title = "Fixture", statement = "Use an in-memory map.", rationale = "Keep writes cheap."
    motivated_by = [ref.requirement("cheap_storage")], affects = [ref.component("adapter")]
}
impl.Bind(ref.component("middleware")) { code = [impl.glob("src/middleware.ts")] }
impl.Bind(ref.component("adapter")) { code = [impl.glob("src/adapter.ts")] }
