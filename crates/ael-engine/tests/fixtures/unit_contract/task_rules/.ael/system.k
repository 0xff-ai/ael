import ael
import ael.impl
import ael.ref


ael.Component("tasks") {
    title = "Tasks", statement = "Queue jobs."
    preserves = [ref.invariant("recoverable")]
}
impl.Bind(ref.component("tasks")) { code = [impl.glob("src/**")] }
ael.Config(ref.component("tasks"), "mode") {
    title = "Mode", statement = "Select the delivery mode."
    values = ["offline", "local", "remote"]
}
ael.Config(ref.component("tasks"), "confirm") {
    title = "Confirmation", statement = "Choose when to confirm a job."
    values = ["early", "synced"]
}
ael.Operation(ref.component("tasks"), "publish") {
    title = "Publish", statement = "Accept a job."
    when = [ael.ConfigGate { config = ref.component("tasks").config("mode"), any_of = ["local", "remote"] }]
    preserves = [ref.invariant("durable")]
}
impl.Bind(ref.component("tasks").operation("publish")) { code = [impl.symbol("publish")] }
ael.Operation(ref.component("tasks"), "confirm") {
    title = "Confirm", statement = "Confirm the job."
    preserves = [ref.invariant("durable")]
}
impl.Bind(ref.component("tasks").operation("confirm")) { code = [impl.symbol("confirm")] }
ael.Operation(ref.component("tasks"), "deduplicate") {
    title = "Deduplicate", statement = "Reject duplicate job IDs."
    preserves = [ref.invariant("unique_ticket")]
}
ael.Invariant("unique_ticket") {
    title = "Tickets", statement = "Job IDs are unique."
    scope = [
        ref.component("tasks").operation("publish")
        ref.component("tasks").operation("deduplicate")
    ]
}
impl.Bind(ref.invariant("unique_ticket")) { verifiers = [impl.file("tests/ids.rs")] }
ael.Assumption("storage") {
    title = "Stable medium", statement = "The device honors a sync."
    status = "challenged", if_broken = "A confirmed job can disappear."
}
ael.Measure("lag") {
    title = "Lag", statement = "Time from sync to confirmation.", unit = "ms"
    scope = [ref.component("tasks")]
}
ael.Invariant("durable") {
    title = "Durable", statement = "Confirm only after sync."
    description = "A receipt alone never confirms a job."
    scope = [ref.component("tasks")]
    when = [
        ael.ConfigGate { config = ref.component("tasks").config("confirm"), any_of = ["synced"] }
        ael.ConfigGate { config = ref.component("tasks").config("mode"), any_of = ["remote"] }
    ]
    assumes = [ref.assumption("storage")]
    bounds = [ael.Bound { measure = ref.measure("lag"), op = "<=", limit = 20, workload = "single job" }]
}
ael.Invariant("recoverable") {
    title = "Recovery", statement = "Rebuild the queue on restart."
    scope = [ref.component("tasks")]
    assumes = [ref.assumption("storage")]
}
ael.Constraint("local_only") {
    title = "Local", category = "policy", statement = "Keep all jobs on this host."
    rationale = "The offline host cannot reach the broker."
    scope = [ref.component("tasks")]
    when = [ael.ConfigGate { config = ref.component("tasks").config("mode"), any_of = ["offline"] }]
}
