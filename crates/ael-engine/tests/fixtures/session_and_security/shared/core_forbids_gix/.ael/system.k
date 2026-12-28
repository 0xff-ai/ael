import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Fixture", statement = "Core."
    forbids = [ref.component("gix")]
}
ael.Component("gix") { title = "Fixture", statement = "Git library.", external = True }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
