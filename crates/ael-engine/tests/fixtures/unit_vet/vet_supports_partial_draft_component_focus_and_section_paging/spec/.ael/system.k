import ael
import ael.impl
import ael.ref


ael.Component("api") { title = "API", statement = "HTTP layer." }
ael.Component("core") { title = "Core", statement = "Core domain." }
ael.Component("util") { title = "Util", statement = "Helpers." }

impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**")] }
impl.Bind(ref.component("util")) { code = [impl.glob("src/util/**")] }
