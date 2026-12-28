import ael.impl
import ael.ref
import packs.security as security

impl.Bind(ref.component("edge")) {
    code = [impl.glob("src/http/**"), impl.symbol("EdgeServer")]
}
impl.Bind(ref.invariant("valid_input")) {
    verifiers = [impl.symbol("test_valid")]
}
security.Label(ref.component("core")) { privilege = "privileged" }
security.Label(ref.component("edge").operation("sanitize")) { sanitizes = [ref.invariant("valid_input")] }
