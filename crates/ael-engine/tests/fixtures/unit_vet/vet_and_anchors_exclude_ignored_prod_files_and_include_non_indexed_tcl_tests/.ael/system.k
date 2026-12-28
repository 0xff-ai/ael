import ael
import ael.impl
import ael.ref


ael.Component("comp_a") { title = "A", statement = "A component." }
impl.Bind(ref.component("comp_a")) { code = [impl.glob("src/a.c")] }
