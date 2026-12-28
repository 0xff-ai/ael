import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
ael.Operation(ref.Component("a"), "check") { title = "Check", statement = "Check a value." }
impl.Bind(ref.Component("a")) {
    code = [impl.Glob("src/**")]
}
impl.Bind(ref.Component("a").operation("check")) {
    code = [impl.Label("guard")]
}
