import ael
import ael.impl
import ael.ref


ael.Component("group") { title = "Group", statement = "Top-level subsystem." }
ael.Component("a") { title = "A", statement = "Child A.", parent = ref.component("group") }
ael.Component("b") { title = "B", statement = "Child B.", parent = ref.component("group") }
ael.Component("c") { title = "C", statement = "Child C.", parent = ref.component("group") }
ael.Component("d") { title = "D", statement = "Child D.", parent = ref.component("group") }
ael.State(ref.component("a"), "session") {
    title = "Session"
    statement = "Tracks active session state."
    form = "cache"
    invalidation = "Expires on logout."
    phases = ["cold", "warm"]
    transitions = [
        ael.Transition {
            from = "cold"
            to = "warm"
            via = [ref.component("a").operation("warm_up")]
            condition = "First request succeeds."
        }
    ]
}
ael.Operation(ref.component("a"), "warm_up") {
    title = "Warm up"
    statement = "Loads session state."
    reads = [ref.component("a").state("session")]
    writes = [ref.component("a").state("session")]
}
ael.Requirement("fast") { title = "Fast", statement = "Stay fast." }
ael.Requirement("fresh") { title = "Fresh", statement = "Stay fresh." }
ael.Decision("dec_one") {
    title = "Decision one"
    statement = "First decision."
    rationale = "First reason."
    affects = [ref.component("a")]
}
ael.Decision("dec_two") {
    title = "Decision two"
    statement = "Second decision."
    rationale = "Second reason."
    affects = [ref.component("a")]
}
ael.Tradeoff("speed_vs_freshness") {
    title = "Speed versus freshness"
    statement = "Cache warm sessions at the cost of explicit invalidation."
    rationale = "Cold loads are expensive."
    via = [ref.component("a").state("session")]
    sides = [
        ael.TradeoffSide { item = ref.requirement("fast"), direction = "improves", explanation = "Avoids cold loads." }
        ael.TradeoffSide { item = ref.requirement("fresh"), direction = "degrades", explanation = "Needs invalidation." }
    ]
}
