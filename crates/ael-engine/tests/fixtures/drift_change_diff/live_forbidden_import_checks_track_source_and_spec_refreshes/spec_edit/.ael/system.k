import ael
import ael.impl
import ael.ref


ael.Component("caller") { title = "Fixture", statement = "Caller.", forbids = [ref.component("target"), ref.component("helper")] }
ael.Component("helper") { title = "Fixture", statement = "Helper." }
ael.Component("target") { title = "Fixture", statement = "Target." }
impl.Bind(ref.component("caller")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("helper")) { code = [impl.glob("helper.ts")] }
impl.Bind(ref.component("target")) { code = [impl.glob("target.ts")] }
