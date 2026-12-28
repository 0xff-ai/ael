import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Core", statement = "Core TS." }
ael.Component("api") { title = "API", statement = "API TS." }
ael.Component("catchall") { title = "Catchall", statement = "Sibling catchall." }
ael.Component("native_a") { title = "Native A", statement = "C caller." }
ael.Component("native_b") { title = "Native B", statement = "C callee." }

impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**")] }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**")] }
impl.Bind(ref.component("catchall")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("native_a")) { code = [impl.glob("native/a.c")] }
impl.Bind(ref.component("native_b")) { code = [impl.glob("native/b.h")] }
