import ael
import ael.impl
import ael.ref

ael.Component("a") {
    title = "A"
    statement = "Core component."
    preserves = [ref.Invariant("safe")]
    binds = [impl.Bind {code = [impl.Glob("src/**")]}]
}
ael.Invariant("safe") {
    title = "Safe"
    statement = "Must hold."
    scope = [ref.Component("a")]
    binds = [impl.Bind {verifiers = [impl.Symbol("missing_test")]}]
}
