import ael
import ael.ref
ael.Requirement("r1") { title = "Fixture", statement = "R1." }
ael.Requirement("r2") { title = "Fixture", statement = "R2." }
ael.Tradeoff("t1") {
title = "Fixture", statement = "Tension."
sides = [
ael.TradeoffSide { item = ref.requirement("r1"), direction = "improves", explanation = "better" }
ael.TradeoffSide { item = ref.requirement("r2"), direction = "degrades", explanation = "worse" }
]
}
