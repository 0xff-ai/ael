import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "load") { title = "Fixture", statement = "Load." }
impl.Bind(ref.component("core")) { code = [impl.glob("pkg/**")] }
impl.Bind(ref.component("core").operation("load")) { code = [impl.symbol("Loader", file = "pkg/loading.py")] }
