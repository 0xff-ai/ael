import ael
import ael.impl
import ael.ref


ael.Component("caller") {
    title = "Fixture", statement = "Existing caller."
    uses = [ref.component("legacy")]
}
impl.Bind(ref.component("caller")) { code = [impl.glob("src/**")] }
