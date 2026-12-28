import ael
import ael.impl
import ael.ref

ael.Component("caller") { title="Caller",statement="Task contracts." }
ael.Operation(ref.component("caller"), "contracts") { title="Contracts", statement="Type contracts." }
impl.Bind(ref.component("caller")) { code = [impl.glob("caller/**")] }
impl.Bind(ref.component("caller").operation("contracts")) { code = [impl.symbol("Task"), impl.symbol("Job"), impl.symbol("Code")] }