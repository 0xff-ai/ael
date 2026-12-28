import ael
import ael.impl
import ael.ref

ael.Component("spec_core") {
    title = "Formal specification core"
    statement = "The specification core defines the contracts that guide changes to the runtime."
}
impl.Bind(ref.component("spec_core")) { code = [impl.glob("specs/**")] }

ael.Component("app") {
    title = "Application code"
    statement = "The application component contains the Go entry point for the runtime."
}
impl.Bind(ref.component("app")) { code = [impl.glob("cmd/**")] }
