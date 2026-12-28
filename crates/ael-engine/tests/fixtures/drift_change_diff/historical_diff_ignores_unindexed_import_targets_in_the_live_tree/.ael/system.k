import ael
import ael.impl
import ael.ref


ael.Component("caller") { title = "Fixture", statement = "Caller.", forbids = [ref.component("target")] }
ael.Component("target") { title = "Fixture", statement = "Target." }
impl.Bind(ref.component("caller")) { code = [impl.glob("src/caller.ts")] }
impl.Bind(ref.component("target")) { code = [impl.glob("src/vendor/**")] }
