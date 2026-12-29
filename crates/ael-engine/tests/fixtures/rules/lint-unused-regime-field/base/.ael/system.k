import ael
import ael.ref

schema Regime(ael.Regime):
    mode?: ["fast" | "safe"]
    tier?: ["free" | "paid"]

ael.Component("a") { title = "A", statement = "Core component." }
ael.Constraint("c") {
    title = "C", statement = "Writes reach disk.", category = "policy", scope = [ref.component("a")]
    holds_in = [Regime {mode = ["safe"]}]
}
