import ael
import ael.impl
import ael.ref


ael.Constraint("crate_isolation") {
    category = "security", title = "Fixture", scope = [ref.component("caller_crate")]
    statement = "caller_crate must never depend on forbidden_crate."
}
ael.Component("forbidden_crate") { title = "Fixture", statement = "Restricted internal crate." }
ael.Component("caller_crate") {
    title = "Fixture", statement = "Caller crate."
    forbids = [ael.Forbid(ref.component("forbidden_crate")) { per = [ref.constraint("crate_isolation")], reason = "Enforce strict workspace crate boundary." }]
}
impl.Bind(ref.component("forbidden_crate")) { code = [impl.glob("crates/forbidden-crate/**")] }
impl.Bind(ref.component("caller_crate")) { code = [impl.glob("crates/caller-crate/**")] }
