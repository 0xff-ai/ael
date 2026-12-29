import ael
import ael.impl
import ael.ref

import packs.security as security

ael.Component("edge") { title = "Edge", statement = "Untrusted ingress.", uses = [ref.Component("vault")] }
ael.Component("vault") { title = "Vault", statement = "Privileged sink." }
ael.Operation("exec") { owner = ref.Component("vault"), title = "Exec", statement = "Privileged action." }
ael.Operation("handle") {
    owner = ref.Component("edge")
    title = "Handle"
    statement = "Forwards untrusted input."
    calls = [ref.Operation("exec")]
}
security.Label(ref.Component("edge")) { privilege = "untrusted" }
security.Label(ref.Component("vault")) { privilege = "privileged" }
