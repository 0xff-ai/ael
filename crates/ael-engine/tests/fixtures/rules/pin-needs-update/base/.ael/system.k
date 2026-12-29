import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
ael.Operation(ref.Component("a"), "greet") { title = "Greet", statement = "Greet a caller." }
impl.Bind(ref.Component("a")) {
    code = [impl.Glob("src/**")]
}
impl.Bind(ref.Component("a").operation("greet")) {
    code = [impl.Symbol("greet")]
}
