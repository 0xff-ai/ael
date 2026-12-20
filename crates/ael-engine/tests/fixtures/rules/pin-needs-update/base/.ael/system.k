import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
ael.Operation(ref.component("a"), "greet") { title = "Greet", statement = "Greet a caller." }
impl.Bind(ref.component("a")) {
    code = [impl.glob("src/**")]
}
impl.Bind(ref.component("a").operation("greet")) {
    code = [impl.symbol("greet")]
}
