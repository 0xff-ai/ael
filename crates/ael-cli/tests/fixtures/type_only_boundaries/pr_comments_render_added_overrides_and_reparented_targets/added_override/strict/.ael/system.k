import ael
import ael.ref
ael.Component("parent") {
    title = "Parent", statement = "Parent."
    forbids = [ael.Forbid(ref.component("target")) {reason = "Rank"}]
}
ael.Component("target") {title = "Target", statement = "Target."}
