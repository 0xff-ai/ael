import ael
import ael.ref

ael.Interface("rdb_format") {
    mechanism = "format"
    title = "Fixture", statement = "Binary snapshot format."
}

ael.Component("keyspace") {
    title = "Fixture", statement = "In-memory keyspace store."
}

ael.Component("rdb") {
    title = "Fixture", statement = "Snapshot writer."
    implements = [ref.interface("rdb_format")]
}

ael.Operation(ref.component("rdb"), "bgsave") {
    title = "Fixture", statement = "Fork and persist an RDB snapshot."
}

ael.Component("replication") {
    title = "Fixture", statement = "Primary-to-replica streaming."
    uses = [
        ref.component("keyspace")
        ael.Use(ref.component("rdb")) {
            purpose = "Streams full RDB snapshots on PSYNC2 fallback."
            via = [ref.interface("rdb_format")]
            parts = [ref.component("rdb").operation("bgsave")]
        }
    ]
}
