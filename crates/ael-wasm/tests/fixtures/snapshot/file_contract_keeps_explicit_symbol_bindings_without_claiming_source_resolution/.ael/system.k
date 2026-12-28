import ael
import ael.impl
import ael.ref

ael.Component("queue") { title = "Queue", statement = "Accepts jobs.", uses = [ref.component("store")] }
ael.Component("store") { title = "Store", statement = "Store jobs." }
ael.Operation(ref.component("store"), "put") {
    title = "Put", statement = "Save a job.", effects = ["io"]
}
ael.Requirement("receipt") { title = "Receipt", statement = "Every submission gets a ticket." }
impl.Bind(ref.requirement("receipt")) { gaps = [impl.Gap { reason = "Duplicate submissions" }] }
impl.Bind(ref.component("queue")) { code = [impl.glob("src/**")] }
ael.Config(ref.component("queue"), "mode") {
    title = "Mode", statement = "Select the confirmation policy."
}
ael.Assumption("storage") {
    title = "Barriers", statement = "Syncs survive a power loss."
    if_broken = "The queue can lose confirmed jobs."
}
ael.Invariant("durable") {
    title = "Durable", statement = "Wait for sync."
    scope = [ref.component("queue").operation("enqueue")]
    assumes = [ref.assumption("storage")]
    when = [ael.ConfigGate { config = ref.component("queue").config("mode"), any_of = ["stable"] }]
}
impl.Bind(ref.invariant("durable")) {
    verifiers = [impl.file("tests/sync.rs", purpose = "A receipt survives a restart.")]
}
ael.Decision("confirm_after_sync") {
    title = "Confirmation order", statement = "Sync before sending the receipt."
    rationale = "Clients rely on the receipt after a crash."
    affects = [ref.component("store")]
    motivated_by = [ref.invariant("durable")]
}
ael.Decision("memory_only") {
    title = "Counters", statement = "Read counters from memory."
    rationale = "Polling must work when the disk is unavailable."
    affects = [ref.component("queue").operation("unrelated")]
}
ael.Operation(ref.component("queue"), "enqueue") {
    title = "Enqueue", statement = "Queue a job."
    preserves = [ref.invariant("durable")]
    satisfies = [ref.requirement("receipt")]
    effects = ["blocking"]
    calls = [ref.component("store").operation("put")]
}
ael.Flow("submit") {
    title = "Submit", statement = "Submit a job.", mode = "pipeline"
    steps = [ref.component("queue").operation("enqueue")]
    effects = { forbids = ["unsafe"] }
}
ael.Operation(ref.component("queue"), "unrelated") {
    title = "Poll", statement = "Check an in-memory counter."
    effects = { forbids = ["io"] }
}
impl.Bind(ref.component("queue").operation("unrelated")) {
    code = [impl.file("src/poll.rs", purpose = "Reads job counters."), impl.label("counter")]
    verifiers = [impl.file("tests/poll.rs")]
}
ael.Operation(ref.component("queue"), "inspect") { title = "Inspect", statement = "Look up a job." }
impl.Bind(ref.component("queue").operation("enqueue")) {
    code = [impl.symbol("route", "src/queue.rs", purpose = "Read the job."), impl.symbol("store")]
}
impl.Bind(ref.component("queue").operation("inspect")) {
    code = [impl.symbol("route", "src/queue.rs", purpose = "Read the ticket.")]
}
