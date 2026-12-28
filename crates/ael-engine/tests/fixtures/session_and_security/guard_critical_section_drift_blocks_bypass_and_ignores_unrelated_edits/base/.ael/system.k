import ael
import ael.impl
import ael.ref

ael.Component("wal") { title = "Fixture", statement = "Write-ahead log." }
ael.Invariant("wal_durability") {
    category = "safety"
    title = "Fixture", statement = "Committed batches must write and sync the WAL before returning."
    scope = [ref.component("wal")]
}
ael.Operation(ref.component("wal"), "commit") {
    preserves = [ref.invariant("wal_durability")]
    title = "Fixture", statement = "Commit a write batch."
}
impl.Bind(ref.component("wal")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("wal").operation("commit")) {
    code = [impl.symbol("commit", file = "src/batch.rs")]
}
impl.Bind(ref.invariant("wal_durability")) {
    verifiers = [impl.label("wal_fsync_barrier")]
}
