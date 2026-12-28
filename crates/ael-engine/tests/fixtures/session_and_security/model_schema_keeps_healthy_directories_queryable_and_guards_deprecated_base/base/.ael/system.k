import ael
import ael.impl
import ael.ref


ael.Component("healthy") { title = "Fixture", statement = "Healthy component." }
impl.Bind(ref.component("healthy")) { code = [impl.glob("src/healthy.rs")] }
