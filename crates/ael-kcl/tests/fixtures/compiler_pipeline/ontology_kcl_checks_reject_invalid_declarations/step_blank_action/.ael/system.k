import ael
import ael.ref
ael.Component("edge") { title = "Fixture", statement = "Edge." }
ael.Flow("bad_flow") {
mode = "pipeline"
title = "Fixture", statement = "Bad flow."
steps = [ael.Step(ref.component("edge")) { action = "   " }]
}
