import ael
import ael.impl
import ael.ref
ael.Component("parent") {
    title = "Parent", statement = "Parent."
    forbids = [ael.Forbid(ref.component("target")) {reason = "Rank", allow_explicit_type_only_imports = False}]
}
ael.Component("child") {title = "Child", statement = "Child.", parent = ref.component("parent"), forbids = [ael.Forbid(ref.component("target")) {reason = "Type boundary", allow_explicit_type_only_imports = True}]}
ael.Component("target") {title = "Target", statement = "Target."}
impl.Bind(ref.component("child")) {code = [impl.glob("app/**")]}
impl.Bind(ref.component("target")) {code = [impl.glob("private/**")]}
