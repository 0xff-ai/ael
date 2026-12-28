import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(ref.component("core"), "alpha") { title = "Alpha", statement = "Alpha." }
ael.Operation(ref.component("core"), "beta") { title = "Beta", statement = "Beta." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("core").operation("alpha")) { code = [impl.label("alpha")] }
impl.Bind(ref.component("core").operation("beta")) { code = [impl.label("beta")] }
