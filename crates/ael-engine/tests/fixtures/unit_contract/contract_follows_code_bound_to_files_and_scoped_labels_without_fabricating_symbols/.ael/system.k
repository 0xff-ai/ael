import ael
import ael.impl
import ael.ref


ael.Component("queue") { title = "Queue", statement = "Accepts jobs." }
impl.Bind(ref.component("queue")) {
    code = [impl.glob("src/queue.rs", purpose = "Records job IDs.")]
}
ael.Component("other") { title = "Other", statement = "Serves reports." }
impl.Bind(ref.component("other")) { code = [impl.glob("src/other.rs")] }
ael.Operation(ref.component("queue"), "submit") {
    title = "Submit", statement = "Return the original ticket on retry."
    preserves = [ref.invariant("recoverable")]
}
ael.Invariant("recoverable") {
    title = "Recovery", statement = "Published tickets survive a restart."
    scope = [ref.component("queue").operation("submit")]
}
impl.Bind(ref.component("queue").operation("submit")) {
    code = [impl.file("src/queue.rs", purpose = "Records job IDs.")]
    verifiers = [impl.file("tests/queue.rs", purpose = "Resubmits a job.")]
}
ael.Operation(ref.component("queue"), "confirm") {
    title = "Confirm", statement = "Wait for commit."
}
impl.Bind(ref.component("queue").operation("confirm")) {
    code = [impl.label("receipt", purpose = "Releases the receipt.")]
}
