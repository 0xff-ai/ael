import ael
import ael.ref
ael.Component("parent") {
    title = "Parent", statement = "Parent."
    forbids = [ael.Forbid(ref.component("target")) {reason = "Rank"}]
}
ael.Component("target") {title = "Target", statement = "Target."}
ael.Component("child") {
    title = "Child", statement = "Child.", parent = ref.component("parent")
    forbids = [ael.Forbid(ref.component("target")) {reason = "Types", allow_explicit_type_only_imports = True}]
}
