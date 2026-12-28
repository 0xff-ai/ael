import ael
import ael.impl
import ael.ref
ael.Component("core") { title = "Core", statement = "Core." }
impl.Bind(ref.component("core")) {
    code = [impl.glob("src/**"), impl.glob("src/["), impl.file("src/a.rs")]
}
