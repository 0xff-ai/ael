import ael
import ael.impl
import ael.ref

import packs.security as security

ael.Component("edge") { title = "Edge", statement = "Untrusted ingress.", uses = [ref.component("vault")] }
ael.Component("vault") { title = "Vault", statement = "Privileged sink." }
ael.Operation(ref.component("vault"), "exec") { title = "Exec", statement = "Privileged action." }
ael.Operation(ref.component("edge"), "handle") {
    title = "Handle"
    statement = "Forwards untrusted input."
    calls = [ref.component("vault").operation("exec")]
}
security.Label(ref.component("edge")) { privilege = "untrusted" }
security.Label(ref.component("vault")) { privilege = "privileged" }
