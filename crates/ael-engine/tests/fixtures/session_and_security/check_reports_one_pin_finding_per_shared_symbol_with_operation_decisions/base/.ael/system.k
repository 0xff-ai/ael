import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run." }
ael.Decision("component_storage") {
    title = "Fixture", statement = "Choose storage.", rationale = "Keep it simple."
    affects = [ref.component("core")]
}
ael.Decision("operation_contract") {
    title = "Fixture", statement = "Return the count.", rationale = "Callers need the count."
    affects = [ref.component("core").operation("run")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**"), impl.symbol("run")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run")] }
