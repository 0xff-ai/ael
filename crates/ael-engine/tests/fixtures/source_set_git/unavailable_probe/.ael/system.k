import ael
import ael.impl
import ael.ref


ael.Component("caller") { title="Caller", statement="Caller", forbids=[ref.component("private")] }
ael.Component("private") { title="Private", statement="Private" }
impl.Bind(ref.component("caller")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("private")) { code = [impl.glob("private/**")] }
