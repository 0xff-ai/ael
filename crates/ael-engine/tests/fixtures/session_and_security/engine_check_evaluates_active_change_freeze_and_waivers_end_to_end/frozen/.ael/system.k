import ael
import ael.impl
import ael.ref


ael.Component("legacy") { title = "Fixture", statement = "Legacy subsystem." }
impl.Bind(ref.component("legacy")) { code = [impl.glob("src/legacy.rs")] }

ael.Component("caller") {
    title = "Fixture", statement = "Caller subsystem."
    uses = [ref.component("legacy")]
    forbids = [ref.component("legacy")]
}
impl.Bind(ref.component("caller")) { code = [impl.glob("src/caller.rs")] }
