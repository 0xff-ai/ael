import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Fixture", statement = "Core."
    forbids = [ref.component("gix"), ref.component("runtime")]
}
ael.Component("gix") { title = "Fixture", statement = "Git library.", external = True }
ael.Component("runtime") { title = "Fixture", statement = "External runtime.", external = True }
impl.Bind(ref.component("runtime")) { code = [impl.package("kcl-lang")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
