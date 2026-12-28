import ael
import ael.impl
import ael.ref
import packs.security as security

ael.Invariant("valid_input") {
    category = "security"
    title = "Fixture", statement = "Validated before priv."
    scope = [ref.component("edge"), ref.component("core")]
}

ael.Component("edge") { title = "Fixture", statement = "Edge proxy.", uses = [ref.component("core")], preserves = [ref.invariant("valid_input")] }
ael.Component("core") { title = "Fixture", statement = "Privileged core.", preserves = [ref.invariant("valid_input")] }
ael.Interface("http") { mechanism = "api", title = "Fixture", statement = "Public HTTP API." }
ael.Operation(ref.component("edge"), "ingest") {
    title = "Fixture", statement = "Ingest HTTP request."
    interface = ref.interface("http")
    calls = [ref.component("edge").operation("sanitize")]
    effects = ["io"]
}
ael.Operation(ref.component("edge"), "sanitize") {
    title = "Fixture", statement = "Validate and sanitize payload."
    calls = [ref.component("core").operation("exec")]
    effects = { forbids = ["blocking"] }
}
ael.Operation(ref.component("core"), "exec") {
    title = "Fixture", statement = "Execute privileged operation."
}

impl.Bind(ref.component("edge")) { code = [impl.glob("src/edge/**")] }
security.Label(ref.interface("http")) { integrity = "untrusted", confidentiality = "public" }
