import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
ael.Operation("check") { owner = ref.Component("a"), title = "Check", statement = "Check a value." }
impl.Bind(ref.Component("a")) {
    code = [impl.Glob("src/**")]
}
impl.Bind(ref.Operation("check")) {
    code = [impl.Label("guard")]
}
