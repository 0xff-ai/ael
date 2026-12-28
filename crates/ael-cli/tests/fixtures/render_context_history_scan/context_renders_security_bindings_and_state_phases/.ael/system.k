import ael
import ael.impl
import ael.ref

import packs.security as security

ael.Component("vault") {
    title = "Fixture", statement = "Secret storage boundary."
    implements = [ref.interface("vault_api")]
}

ael.Interface("vault_api") {
    mechanism = "wire"
    title = "Fixture", statement = "Authenticated RPC endpoint."
}

ael.State(ref.component("vault"), "keys") {
    form = "store"
    phases = ["active", "rotating", "revoked"]
    title = "Fixture", statement = "Keyring records."
}

ael.Invariant("no_raw_key_leak") {
    category = "security"
    title = "Fixture", statement = "Raw key bytes must never cross unencrypted boundaries."
    scope = [ref.component("vault")]
}

ael.Operation(ref.component("vault"), "unseal") {
    title = "Fixture", statement = "Validate caller token and unseal key."
}

security.Label(ref.component("vault")) { privilege = "privileged" }
security.Label(ref.interface("vault_api")) { integrity = "untrusted", confidentiality = "internal" }
security.Label(ref.component("vault").state("keys")) { integrity = "trusted", confidentiality = "secret" }
security.Label(ref.component("vault").operation("unseal")) { sanitizes = [ref.invariant("no_raw_key_leak")] }
