import ael
import ael.impl
import ael.ref


ael.Component("app") { title = "App", statement = "App.", uses = [ref.component("util")], forbids = [ref.component("storage")] }
ael.Component("storage") { title = "Storage", statement = "Storage." }
ael.Component("util") { title = "Util", statement = "Util." }
ael.Component("other") { title = "Other", statement = "Other." }
ael.Requirement("req_handle") { title = "Handle", statement = "Handles requests." }
ael.Requirement("req_other") { title = "Other", statement = "Other work." }
ael.Invariant("inv_app") { title = "App inv", statement = "Isolated.", scope = [ref.component("app")] }
ael.Operation(ref.component("app"), "handle") {
    title = "Handle", statement = "Handles one request."
    satisfies = [ref.requirement("req_handle")]
    preserves = [ref.invariant("inv_app")]
}
ael.Operation(ref.component("other"), "work") {
    title = "Work", statement = "Other work."
    satisfies = [ref.requirement("req_other")]
}
impl.Bind(ref.component("app")) { code = [impl.glob("src/app*.rs"), impl.glob("src/app/**")] }
impl.Bind(ref.component("storage")) { code = [impl.file("src/storage.rs")] }
impl.Bind(ref.component("util")) { code = [impl.file("src/util.rs")] }
impl.Bind(ref.component("other")) { code = [impl.file("src/other.rs")] }
impl.Bind(ref.requirement("req_handle")) { verifiers = [impl.symbol("test_handle")] }
impl.Bind(ref.component("app").operation("handle")) {
    code = [impl.symbol("handle", file = "src/app.rs")]
    verifiers = [impl.symbol("test_handle")]
}
impl.Bind(ref.component("other").operation("work")) { code = [impl.symbol("work", file = "src/other.rs")] }
