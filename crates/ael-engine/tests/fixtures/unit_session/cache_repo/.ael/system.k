import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Core", statement = "Core module." }
ael.Operation(ref.component("core"), "run") { title = "Run", statement = "Run primary logic." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("alpha", file = "src/lib.rs")] }
