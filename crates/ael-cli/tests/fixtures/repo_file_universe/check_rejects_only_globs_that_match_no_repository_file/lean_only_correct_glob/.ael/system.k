import ael
import ael.impl
import ael.ref

ael.Component("spec_core") {
    title = "Formal specification core"
    statement = "The specification core defines the contracts that guide changes to the runtime."
}
impl.Bind(ref.component("spec_core")) { code = [impl.glob("spec/**")] }
