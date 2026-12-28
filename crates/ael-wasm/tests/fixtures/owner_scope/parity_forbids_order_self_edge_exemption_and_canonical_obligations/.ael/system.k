import ael
import ael.impl
import ael.ref

ael.Component("zeta") { title = "Zeta", statement = "Zeta service." }
ael.Component("alpha") { title = "Alpha", statement = "Alpha service." }
ael.Component("parent") {
    title = "Parent", statement = "Parent layer."
    forbids = [
        { target = ref.component("zeta"), reason = "No zeta" },
        { target = ref.component("alpha"), reason = "No alpha" },
        { target = ref.component("child"), reason = "Parent forbids child subtree" },
    ]
}
ael.Component("child") {
    title = "Child", statement = "Child module."
    parent = ref.component("parent")
}
impl.Bind(ref.component("child")) { code = [impl.glob("src/**")] }
ael.Operation(ref.component("child"), "run") {
    title = "Run", statement = "Run work."
    effects = { forbids = ["unsafe"] }
}
ael.Operation(ref.component("child"), "helper") {
    title = "Helper", statement = "Sibling operation in scope."
}
impl.Bind(ref.component("child").operation("run")) {
    code = [impl.file("src/work.rs", purpose = "Runs work.")]
    gaps = [impl.Gap { reason = "Edge case pending" }]
}
ael.Decision("strict_layering") {
    title = "Strict layering", statement = "Isolate child."
    rationale = "Keep dependencies clean."
    affects = [ref.component("child")]
}
