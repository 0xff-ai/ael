import ael
import ael.impl
import ael.ref

ael.Component("store") { title = "Store", statement = "Store jobs." }
ael.Component("outer") { title = "Outer", statement = "Manage jobs.", uses = [ref.component("store")] }
ael.Component("inner") { title = "Inner", statement = "Queue jobs.", parent = ref.component("outer") }
impl.Bind(ref.component("outer")) { code = [impl.glob("src/leaf/**")] }
impl.Bind(ref.component("inner")) { code = [impl.glob("src/**")] }
ael.Operation(ref.component("inner"), "enqueue") { title = "Enqueue", statement = "Queue a job." }
impl.Bind(ref.component("inner").operation("enqueue")) {
    code = [impl.file("src/leaf/jobs.rs", purpose = "Queue a job.")]
}
ael.Invariant("ordered") {
    title = "Order", statement = "Preserve order.", scope = [ref.component("inner")]
}
ael.Constraint("local") {
    title = "Local", statement = "Use local storage.", rationale = "Support offline use."
    category = "platform", scope = [ref.component("outer")]
}
