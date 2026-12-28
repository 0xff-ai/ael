import ael
import ael.ref
ael.Component("caller") {
    title = "Caller", statement = "Caller."
    forbids = [
        ael.Forbid(ref.component("strict")) {reason = "Rank"},
        ael.Forbid(ref.component("types")) {reason = "Types", allow_explicit_type_only_imports = True},
    ]
}
ael.Component("strict") {title = "Strict", statement = "Strict."}
ael.Component("types") {title = "Types", statement = "Types."}
ael.Component("leaf") {title = "Leaf", statement = "Leaf.", parent = ref.component("strict")}
