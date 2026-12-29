import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Caller component." }
ael.Component("b") { title = "B", statement = "Callee component." }
ael.Operation("go") { owner = ref.Component("b"), title = "Go", statement = "Target operation." }
ael.Operation("run") {
    owner = ref.Component("a")
    title = "Run"
    statement = "Calls across boundary without uses."
    calls = [ref.Operation("go")]
}
