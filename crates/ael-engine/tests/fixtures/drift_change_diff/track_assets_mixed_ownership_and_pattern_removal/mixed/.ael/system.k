import ael
import ael.impl
import ael.ref


ael.Component("db") { title = "Database", statement = "Database." }
impl.Bind(ref.component("db")) { code = [impl.glob("db/**")] }
ael.Component("api") { title = "API", statement = "API." }
impl.Bind(ref.component("api")) { code = [impl.glob("db/shared.sql")] }
