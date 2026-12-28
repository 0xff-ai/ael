import ael
import ael.impl
import ael.ref


ael.Component("ledger") {
    title = "Fixture", statement = "Double-entry ledger."
}

ael.Invariant("wal_before_balance") {
    category  = "safety"
    title = "Fixture", statement = "WAL record must flush before balance update."
    scope     = [ref.component("ledger")]
}

ael.Operation(ref.component("ledger"), "transfer") {
    title = "Fixture", statement = "Transfer funds between accounts."
    preserves = [ref.invariant("wal_before_balance")]
}

ael.Config(ref.component("ledger"), "fsync_mode") {
    title = "Fixture", statement = "Controls WAL durability fsync behavior."
    description = "Sync every commit to durable disk.\nSecond line omitted from 1-line summary."
}

impl.Bind(ref.component("ledger").operation("transfer")) {
    code = [impl.symbol("Ledger::transfer")]
}

impl.Bind(ref.invariant("wal_before_balance")) {
    verifiers = [
        impl.symbol("test_wal_before_balance"),
        impl.label("wal_barrier"),
        impl.file("proofs/wal.tla"),
    ]
}
