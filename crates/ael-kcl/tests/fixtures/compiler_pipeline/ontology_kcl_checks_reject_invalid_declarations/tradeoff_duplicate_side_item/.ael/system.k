import ael
import ael.ref
ael.Requirement("r1") { title = "Fixture", statement = "R1." }
ael.Tradeoff("t_dup") {
title = "Fixture", statement = "Duplicate side tension."
rationale = "Why."
sides = [
ael.TradeoffSide { item = ref.requirement("r1"), direction = "improves", explanation = "better" }
ael.TradeoffSide { item = ref.requirement("r1"), direction = "degrades", explanation = "worse" }
]
}
