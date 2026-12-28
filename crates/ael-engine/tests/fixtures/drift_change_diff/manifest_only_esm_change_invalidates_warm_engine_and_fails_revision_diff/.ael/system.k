import ael
import ael.impl
import ael.ref

ael.Component("caller") {
    title = "Fixture", statement = "Caller."
    forbids   = [ref.component("private")]
}
ael.Component("permitted") { title = "Fixture", statement = "Permitted." }
ael.Component("private") { title = "Fixture", statement = "Private." }
impl.Bind(ref.component("caller")) { code = [impl.glob("src/caller/**")] }
impl.Bind(ref.component("permitted")) { code = [impl.glob("src/permitted/**")] }
impl.Bind(ref.component("private")) { code = [impl.glob("src/private/**")] }
