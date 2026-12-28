import ael
import ael.impl
import ael.ref


ael.Component("accounts") { title = "Fixture", statement = "Maintains cached account balances derived from committed ledger postings." }
ael.Component("api") { title = "Fixture", statement = "Receives external client posting requests." }
impl.Bind(ref.component("accounts")) { code = [impl.glob("src/accounts/**")] }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**")] }
