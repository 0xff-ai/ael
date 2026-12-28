import ael
import ael.ref

ael.Interface("other_iface") {
    mechanism = "api"
    title = "Fixture", statement = "Unimplemented interface."
}

ael.Component("keyspace") {
    title = "Fixture", statement = "In-memory keyspace store."
}

ael.Operation(ref.component("keyspace"), "lookup") {
    title = "Fixture", statement = "Lookup key."
}

ael.Component("rdb") {
    title = "Fixture", statement = "Snapshot writer."
}

ael.Component("replication") {
    title = "Fixture", statement = "Primary-to-replica streaming."
    uses = [
        ref.component("rdb")
        ael.Use(ref.component("rdb")) {
            via = [ref.interface("other_iface")]
            parts = [ref.component("keyspace").operation("lookup")]
        }
    ]
}
