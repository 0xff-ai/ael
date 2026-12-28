import ael
import ael.impl
import ael.ref

ael.Component("a") {
    title = "A", statement = "A.",
    forbids = [ref.Component("secret")]
    binds = [impl.Bind {code = [impl.Glob("src/shared/**")]}]
}
ael.Component("b") {
    title = "B", statement = "B.",
    forbids = [ref.Component("secret")]
    binds = [impl.Bind {code = [impl.Glob("src/shared/**")]}]
}
ael.Component("secret") {
    title = "Secret"
    statement = "Secret."
    binds = [impl.Bind {code = [impl.Glob("src/secret/**")]}]
}
