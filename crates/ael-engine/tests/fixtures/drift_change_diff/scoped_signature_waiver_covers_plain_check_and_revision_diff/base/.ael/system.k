import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "first") { title = "Fixture", statement = "First." }
ael.Operation(ref.component("core"), "second") { title = "Fixture", statement = "Second." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("first")) { code = [impl.symbol("run", file = "src/lib.rs")] }
impl.Bind(ref.component("core").operation("second")) { code = [impl.symbol("run")] }
