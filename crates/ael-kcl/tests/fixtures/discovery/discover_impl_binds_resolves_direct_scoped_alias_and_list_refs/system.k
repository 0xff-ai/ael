import ael
import ael.impl
import ael.ref

core = ref.component("core")
ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(core, "run") { title = "Run", statement = "Run." }
ael.Operation(core, "stop") { title = "Stop", statement = "Stop." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run")] }
impl.Bind(core.operation("stop")) { code = [impl.symbol("stop")] }
extra = [impl.Bind(core) { code = [impl.file("src/extra.rs")] }]
