import ael
import ael.impl

ael.Component("a") {
    title = "A"
    statement = "Core."
    binds = [impl.Bind {code = [impl.Symbol("claimed")]}]
}
