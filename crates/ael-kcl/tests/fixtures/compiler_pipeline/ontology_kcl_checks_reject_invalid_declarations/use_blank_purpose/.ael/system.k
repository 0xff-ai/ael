import ael
import ael.ref
ael.Component("rdb") { title = "Fixture", statement = "Snapshot writer." }
ael.Component("replication") {
title = "Fixture", statement = "Primary-to-replica streaming."
uses = [ael.Use(ref.component("rdb")) { purpose = "   " }]
}
