import ael
import ael.impl
import ael.ref

ael.Component("root") { title="Root", statement="Package entry point." }
ael.Component("web") { title="Web", statement="Target." }
ael.Component("cli") { title="Cli", statement="Caller.", forbids=[ref.component("web"), ref.component("root")] }
impl.Bind(ref.component("root")) { code = [impl.glob("app/__init__.py")] }
impl.Bind(ref.component("web")) { code = [impl.glob("app/web/**")] }
impl.Bind(ref.component("cli")) { code = [impl.glob("app/cli/**")] }