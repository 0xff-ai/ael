import ael
import ael.impl
import ael.ref

import packs.security as security

ael.Component("edge") {
    title = "Edge"
    statement = "Untrusted ingress."
    uses = [ref.Component("vault")]
    binds = [security.Bind {privilege = "untrusted"}]
}
ael.Component("vault") {
    title = "Vault"
    statement = "Privileged sink."
    binds = [security.Bind {privilege = "privileged"}]
}
ael.Operation("exec") { owner = ref.Component("vault"), title = "Exec", statement = "Privileged action." }
ael.Operation("handle") {
    owner = ref.Component("edge")
    title = "Handle"
    statement = "Forwards untrusted input."
    calls = [ref.Operation("exec")]
}
