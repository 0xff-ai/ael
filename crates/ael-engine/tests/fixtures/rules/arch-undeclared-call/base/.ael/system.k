import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Caller component." }
ael.Component("b") { title = "B", statement = "Callee component." }
ael.Operation(ref.Component("b"), "go") { title = "Go", statement = "Target operation." }
ael.Operation(ref.Component("a"), "run") {
    title = "Run"
    statement = "Calls across boundary without uses."
    calls = [ref.Component("b").operation("go")]
}
