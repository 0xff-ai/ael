import ael
import ael.impl
import ael.ref
ael.Component("api") { title = "API", statement = "Handles incoming requests.", forbids = [ref.component("storage")] }
ael.Component("storage") { title = "Storage", statement = "Persists durable records." }
ael.Invariant("isolated_storage") { title = "Isolated storage", statement = "API never imports storage directly.", scope = [ref.component("api")] }
ael.Operation(ref.component("api"), "handle") { title = "Handle", statement = "Serve one API request.", preserves = [ref.invariant("isolated_storage")] }
impl.Bind(ref.component("api")) { code = [impl.glob("src/api*.rs"), impl.glob("src/lib.rs")] }
impl.Bind(ref.component("storage")) { code = [impl.glob("src/storage*.rs")] }
impl.Bind(ref.component("api").operation("handle")) { code = [impl.symbol("handle", file = "src/api.rs", purpose = "Request handler.")] }
impl.Bind(ref.invariant("isolated_storage")) { verifiers = [impl.file("src/api.rs")] }

ael.Component("metrics") { title = "Metrics", statement = "Collects counters." }