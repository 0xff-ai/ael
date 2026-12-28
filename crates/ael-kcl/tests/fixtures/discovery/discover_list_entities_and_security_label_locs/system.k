import ael
import ael.ref
import packs.security as security

components = [
    ael.Component("alpha") { title = "Alpha", statement = "Alpha." }
    ael.Component("beta") { title = "Beta", statement = "Beta." }
]
security.Label(ref.component("missing")) { privilege = "privileged" }
