import ael
import ael.impl
import ael.ref


ael.Component("broken") { title = "Fixture", statement = "Broken dir." }
ael.Requirement("r1") { title = "Fixture", statement = "R1." }
ael.Tradeoff("bad_trd") {
    title = "Fixture", statement = "Dup.", rationale = "Why."
    sides = [
        ael.TradeoffSide { item = ref.requirement("r1"), direction = "improves", explanation = "up" }
        ael.TradeoffSide { item = ref.requirement("r1"), direction = "degrades", explanation = "down" }
    ]
}
