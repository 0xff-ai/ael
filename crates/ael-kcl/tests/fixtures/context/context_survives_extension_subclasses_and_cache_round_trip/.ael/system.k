import ael
import ext

ael.System {
    title = "Cached Service"
    statement = "Verifies persistent compile cache round-trip."
}

ext.DomainTerm {
    title = "Lease"
    statement = "Time-bounded ownership grant."
    avoid = ["lock"]
    owner = "consensus"
}

ael.Component("core") {
    title = "Core"
    statement = "Core runtime."
}
