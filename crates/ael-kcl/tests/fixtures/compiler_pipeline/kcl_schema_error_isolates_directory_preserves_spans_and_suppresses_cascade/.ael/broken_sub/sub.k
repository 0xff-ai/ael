import ael
import ael.ref

ael.Component("broken_sub") { title = "Fixture", statement = "Broken subsystem." }
ael.Requirement("r1") { title = "Fixture", statement = "R1." }
ael.Tradeoff("bad_t") {
    title = "Fixture", statement = "Dup."
    rationale = "Because."
    sides = [
        ael.TradeoffSide { item = ref.requirement("r1"), direction = "improves", explanation = "up" }
        ael.TradeoffSide { item = ref.requirement("r1"), direction = "degrades", explanation = "down" }
    ]
}
