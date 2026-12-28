import ael
import ael.ref

ael.Requirement("fast") {
    title = "Fixture", statement = "Fast execution."
}

ael.Invariant("safe") {
    title = "Fixture", statement = "Never corrupts state."
    scope = [ref.component("worker")]
}
