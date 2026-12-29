import ael
import ael.impl

ael.Component("c") {
    title = "C"
    statement = "Core."
    binds = [impl.Bind {code = [impl.Symbol("alpha")]}]
}
