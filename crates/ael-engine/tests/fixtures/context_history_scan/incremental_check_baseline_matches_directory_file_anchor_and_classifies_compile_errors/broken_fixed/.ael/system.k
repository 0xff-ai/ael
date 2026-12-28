import ael
import ael.impl
import ael.ref


ael.Component("c") { title = "C", statement = "C." }
impl.Bind(ref.component("c")) { code = [impl.glob("src/**")] }
ael.Operation(ref.component("c"), "op") { title = "Op", statement = "Op." }
impl.Bind(ref.component("c").operation("op")) { code = [impl.symbol("missing_sym")] }
