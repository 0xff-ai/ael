import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
ael.Operation(ref.component("a"), "check") { title = "Check", statement = "Check a value." }
impl.Bind(ref.component("a")) {
    code = [impl.Glob("src/**")]
}
impl.Bind(ref.component("a").operation("check")) {
    code = [impl.Label("guard")]
}
