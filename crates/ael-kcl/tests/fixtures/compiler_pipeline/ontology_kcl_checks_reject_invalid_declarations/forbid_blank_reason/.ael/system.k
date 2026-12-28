import ael
import ael.ref
ael.Component("edge") { title = "Fixture", statement = "Edge." }
ael.Component("core") {
title = "Fixture", statement = "Core."
forbids = [ael.Forbid(ref.component("edge")) { reason = "   " }]
}
