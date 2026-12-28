import ael
import ael.impl
import ael.ref


ael.Component("api") { title = "Fixture", statement = "API.", forbids = [ref.component("db")] }
ael.Component("db") { title = "Fixture", statement = "Storage." }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api/**"),impl.glob("src/shared/**")] }
impl.Bind(ref.component("db")) { code = [impl.glob("src/db/**")] }
