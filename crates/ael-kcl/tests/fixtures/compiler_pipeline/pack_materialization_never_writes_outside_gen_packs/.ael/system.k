import ael
import ael.ref
import packs.security as security

ael.Component("api") { title = "Fixture", statement = "API." }
security.Label(ref.component("api")) { privilege = "untrusted" }
