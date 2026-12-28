import ael
import ael.ref

ael.Component("auth") { title = "Fixture", statement = "Auth." }
ael.Operation(ref.component(slug = "auth"), "login") { title = "Fixture", statement = "Login." }
