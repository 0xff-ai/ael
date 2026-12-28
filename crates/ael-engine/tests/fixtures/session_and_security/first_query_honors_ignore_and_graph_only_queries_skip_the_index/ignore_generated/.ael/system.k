import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core service." }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run primary logic." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**"), impl.glob("generated/**")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("alpha", file = "src/lib.rs")] }
