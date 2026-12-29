import ael
import ael.ref

schema Regime(ael.Regime):
    mode?: ["fast" | "safe"]
    tier?: ["free" | "paid"]

ael.Component("a") { title = "A", statement = "Core component.", preserves = [ref.Invariant("c")] }
ael.Invariant("c") {
    title = "C", statement = "Writes reach disk.", category = "consistency", scope = [ref.Component("a")]
    holds_in = [Regime {mode = ["safe"]}]
}
