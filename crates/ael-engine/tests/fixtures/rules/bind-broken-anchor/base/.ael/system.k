import ael
import ael.impl

ael.Component("a") {
    title = "A"
    statement = "Core component."
    binds = [impl.Bind {code = [impl.Glob("src/**"), impl.Symbol("missing_fn")]}]
}
