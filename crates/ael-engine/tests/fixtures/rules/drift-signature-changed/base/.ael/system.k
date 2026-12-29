import ael
import ael.impl
import ael.ref

ael.Component("a") {
    title = "A"
    statement = "Core component."
    binds = [impl.Bind {code = [impl.Glob("src/**")]}]
}
ael.Operation("greet") {
    owner = ref.Component("a")
    title = "Greet"
    statement = "Greet a caller."
    binds = [impl.Bind {code = [impl.Symbol("greet")]}]
}
