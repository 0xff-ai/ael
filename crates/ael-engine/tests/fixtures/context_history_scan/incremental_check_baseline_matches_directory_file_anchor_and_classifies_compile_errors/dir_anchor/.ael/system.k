import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(ref.component("core"), "op") { title = "Op", statement = "Op." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("op")) { code = [impl.file("src")] }
