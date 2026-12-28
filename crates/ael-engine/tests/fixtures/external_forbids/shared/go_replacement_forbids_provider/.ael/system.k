import ael
import ael.impl
import ael.ref

ael.Component("caller") { title="Fixture", statement="Caller.", forbids=[ref.component("provider"),ref.component("external")] }
ael.Component("secret") { title="Fixture", statement="Secret." }
ael.Component("provider") { title="Fixture", statement="Provider." }
ael.Component("external") { title="Fixture", statement="Remote dependency.", external=True }
impl.Bind(ref.component("external")) { code = [impl.package("example.com/new")] }
impl.Bind(ref.component("caller")) { code = [impl.glob("cmd/**")] }
impl.Bind(ref.component("secret")) { code = [impl.glob("private/**")] }
impl.Bind(ref.component("provider")) { code = [impl.glob("deps/provider/**")] }