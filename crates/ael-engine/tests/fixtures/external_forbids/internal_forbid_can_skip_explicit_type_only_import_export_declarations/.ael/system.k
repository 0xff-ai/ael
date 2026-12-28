import ael
import ael.impl
import ael.ref


ael.Component("caller") {
    title = "Fixture", statement = "Caller."
    forbids = [ael.Forbid(ref.component("private")) {
        reason = "Keep implementation details private."
        allow_explicit_type_only_imports = True
    }]
}
ael.Component("private") { title = "Fixture", statement = "Private implementation." }
impl.Bind(ref.component("caller")) { code = [impl.glob("app/**")] }
impl.Bind(ref.component("private")) { code = [impl.glob("private/**")] }
