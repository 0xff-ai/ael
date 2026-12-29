import ael
import ael.impl
import ael.ref

ael.Component("a") {
    title = "A"
    statement = "Core component."
    binds = [impl.Bind {code = [impl.Glob("src/**")]}]
}
ael.Operation("check") {
    owner = ref.Component("a")
    title = "Check"
    statement = "Check a value."
    binds = [impl.Bind {code = [impl.Label("guard")]}]
}
