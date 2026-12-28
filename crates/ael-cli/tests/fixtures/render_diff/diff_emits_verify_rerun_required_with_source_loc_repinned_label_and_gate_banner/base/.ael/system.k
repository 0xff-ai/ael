import ael
import ael.impl
import ael.ref

ael.Component("ledger") { title = "Fixture", statement = "Ledger component." }
ael.Invariant("wal_before_balance") { category = "safety", title = "Fixture", statement = "WAL must flush before balance update.", scope = [ref.component("ledger")] }
ael.Operation(ref.component("ledger"), "transfer") { title = "Fixture", statement = "Transfer funds.", preserves = [ref.invariant("wal_before_balance")] }
impl.Bind(ref.component("ledger")) { code = [impl.glob("src/ledger/**")] }
impl.Bind(ref.component("ledger").operation("transfer")) { code = [impl.symbol("Ledger::transfer_count")] }
impl.Bind(ref.invariant("wal_before_balance")) { verifiers = [impl.symbol("test_wal_before_balance"), impl.label("wal_barrier")] }