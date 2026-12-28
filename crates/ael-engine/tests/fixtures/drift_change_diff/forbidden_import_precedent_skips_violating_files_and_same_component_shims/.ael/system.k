import ael
import ael.impl
import ael.ref


ael.Component("caller") { title = "Fixture", statement = "Caller.", forbids = [ref.component("target")] }
ael.Component("helper") { title = "Fixture", statement = "Portable helper." }
ael.Component("target") { title = "Fixture", statement = "Forbidden target." }
impl.Bind(ref.component("caller")) { code = [impl.glob("src/caller/**")] }
impl.Bind(ref.component("helper")) { code = [impl.glob("src/helper.ts")] }
impl.Bind(ref.component("target")) { code = [impl.glob("src/target.ts")] }
