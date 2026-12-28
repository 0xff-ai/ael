import ael
import ael.impl
import ael.ref


ael.Component("queue") { title = "Queue", statement = "Accepts jobs." }
impl.Bind(ref.component("queue")) {
    code = [impl.glob("src/**"), impl.symbol("route", purpose = "Public entry point.")]
}
ael.Requirement("ticket") {
    title = "Submission receipt", statement = "Callers can track a submitted job."
}
impl.Bind(ref.requirement("ticket")) { verifiers = [impl.file("tests/ticket.rs")] }
ael.Operation(ref.component("queue"), "enqueue") {
    title = "Enqueue", statement = "Queue a job."
    description = "Retries reuse the same ticket."
    rationale = "Clients can lose a reply."
    satisfies = [ref.requirement("ticket")]
    effects = { has = ["io", "blocking"], forbids = ["unsafe"] }
    post = ["Return a ticket."]
}
impl.Bind(ref.component("queue").operation("enqueue")) {
    code = [
        impl.symbol("route", purpose = "Read the job.")
        impl.symbol("route", "src/queue.rs", purpose = "Reject invalid tickets.")
        impl.symbol("store", purpose = "Persist the job.")
        impl.symbol("store", "src/queue.rs", purpose = "Queue a job.")
    ]
}
ael.Operation(ref.component("queue"), "inspect") {
    title = "Inspect", statement = "Look up a ticket."
    errors = { expired = "Request a new ticket." }
}
impl.Bind(ref.component("queue").operation("inspect")) {
    code = [
        impl.symbol("route", purpose = "Read the ticket.")
        impl.file("src/queue.rs", purpose = "Look up a ticket.")
    ]
}
