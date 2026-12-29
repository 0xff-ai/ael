import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
ael.Operation("greet") { owner = ref.Component("a"), title = "Greet", statement = "Greet a caller." }
impl.Bind(ref.Component("a")) {
    code = [impl.Glob("src/**")]
}
impl.Bind(ref.Operation("greet")) {
    code = [impl.Symbol("greet")]
}
