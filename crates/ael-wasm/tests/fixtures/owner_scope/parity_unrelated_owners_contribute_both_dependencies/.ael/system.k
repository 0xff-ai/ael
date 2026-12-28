import ael
import ael.impl
import ael.ref

ael.Component("store") { title = "Store", statement = "Store jobs." }
ael.Component("audit") { title = "Audit", statement = "Audit jobs." }
ael.Component("alpha") { title = "Alpha", statement = "Save jobs.", uses = [ref.component("store")] }
ael.Component("beta") { title = "Beta", statement = "Log jobs.", uses = [ref.component("audit")] }
impl.Bind(ref.component("alpha")) { code = [impl.glob("src/leaf/**")] }
impl.Bind(ref.component("beta")) { code = [impl.glob("src/**")] }
ael.Operation(ref.component("alpha"), "enqueue") { title = "Enqueue", statement = "Queue a job." }
impl.Bind(ref.component("alpha").operation("enqueue")) {
    code = [impl.file("src/leaf/shared.rs", purpose = "Queue a job.")]
}
