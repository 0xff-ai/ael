import ael
import ael.impl
import ael.ref

import packs.security as security

ael.Component("edge") { title = "Edge", statement = "Untrusted ingress.", uses = [ref.Component("vault")] }
ael.Component("vault") { title = "Vault", statement = "Privileged sink." }
ael.Operation(ref.Component("vault"), "exec") { title = "Exec", statement = "Privileged action." }
ael.Operation(ref.Component("edge"), "handle") {
    title = "Handle"
    statement = "Forwards untrusted input."
    calls = [ref.Component("vault").operation("exec")]
}
security.Label(ref.Component("edge")) { privilege = "untrusted" }
security.Label(ref.Component("vault")) { privilege = "privileged" }
