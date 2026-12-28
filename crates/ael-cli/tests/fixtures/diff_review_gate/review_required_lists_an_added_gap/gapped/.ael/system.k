import ael
import ael.impl
import ael.ref

ael.Component("ledger") { title = "Ledger", statement = "Keeps balances." }
ael.Invariant("safe") { title = "Safe", statement = "Stays positive.", scope = [ref.component("ledger")] }
impl.Bind(ref.invariant("safe")) { verifiers = [impl.file("proof.txt")] }
impl.Bind(ref.invariant("safe")) { gaps = [impl.Gap { reason = "Crash recovery" }] }
