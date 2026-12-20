import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Caller component." }
ael.Component("b") { title = "B", statement = "Callee component." }
ael.Operation(ref.component("b"), "go") { title = "Go", statement = "Target operation." }
ael.Operation(ref.component("a"), "run") {
    title = "Run"
    statement = "Calls across boundary without uses."
    calls = [ref.component("b").operation("go")]
}
