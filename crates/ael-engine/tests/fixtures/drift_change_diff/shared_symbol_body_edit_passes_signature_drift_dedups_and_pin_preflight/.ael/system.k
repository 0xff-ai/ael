import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run." }
ael.Operation(ref.component("core"), "run2") { title = "Fixture", statement = "Run again." }
impl.Bind(ref.component("core")) {
    code = [impl.glob("src/**"), impl.symbol("run", file = "src/lib.rs")]
}
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run", file = "src/lib.rs")] }
impl.Bind(ref.component("core").operation("run2")) { code = [impl.symbol("run", file = "src/lib.rs")] }
