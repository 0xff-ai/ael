import ael
import ael.impl
import ael.ref


ael.Component("app") {
    title = "App"
    statement = "Application layer."
    forbids = [ref.component("db")]
}
ael.Component("db") {
    title = "DB"
    statement = "Database layer."
}

impl.Bind(ref.component("app")) { code = [impl.glob("src/app/**")] }
impl.Bind(ref.component("db")) { code = [impl.glob("src/db/**")] }
