import ael
import ael.impl
import ael.ref

ael.Component("caller") { title="Fixture", statement="Caller.", forbids=[ref.component("external")] }
ael.Component("tools") { title="Fixture", statement="Tools." }
ael.Component("external") { title="Fixture", statement="External dependency.", external=True }
impl.Bind(ref.component("external")) { code = [impl.package("subprocess")] }
impl.Bind(ref.component("caller")) { code = [impl.glob("app/**")] }
impl.Bind(ref.component("tools")) { code = [impl.glob("tools/**")] }