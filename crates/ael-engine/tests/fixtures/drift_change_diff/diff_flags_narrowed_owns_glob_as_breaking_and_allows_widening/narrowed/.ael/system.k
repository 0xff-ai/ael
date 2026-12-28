import ael
import ael.impl
import ael.ref

ael.Component("engine") { title = "Engine", statement = "Engine." }
impl.Bind(ref.component("engine")) { code = [impl.glob("packages/engine/src/index.ts")] }
