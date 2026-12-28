import ael
import ael.impl
import ael.ref

ael.Component("jobs") { title = "Jobs", statement = "Queue jobs." }
ael.Operation(ref.component("jobs"), "enqueue") { title = "Add", statement = "Add job." }
impl.Bind(ref.component("jobs").operation("enqueue")) {
    code = [impl.file("src/jobs.rs")]
    verifiers = [impl.symbol("check", "tests/jobs.rs")]
}
