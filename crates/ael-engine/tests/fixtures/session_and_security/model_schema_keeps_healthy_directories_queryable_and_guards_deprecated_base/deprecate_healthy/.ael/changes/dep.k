import ael.change
import ael.ref


change.Change("dep") {
    title = "Fixture", statement = "Deprecate healthy."
    rationale = "Test base schema guard."
    base = "HEAD"
    deprecates = [ref.component("healthy")]
}
