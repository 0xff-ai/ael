import ael
import ael.impl
import ael.ref

ael.Component("plugins") { title="Plugins", statement="Target." }
ael.Component("core") { title="Core", statement="Caller.", forbids=[ref.component("plugins")] }
impl.Bind(ref.component("plugins")) { code = [impl.glob("app/plugins/**")] }
impl.Bind(ref.component("core")) { code = [impl.glob("app/core/**")] }