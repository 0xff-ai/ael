import ael
import ael.ref

ael.Component("root") {
    title = "Fixture", statement = "Root coordinator."
    uses = [
        ref.component("healthy_sub")
        ref.component("broken_sub")
        ref.component("really_missing")
    ]
}
