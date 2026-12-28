import ael
import ael.impl
import ael.ref
ael.Component("http") { title = "HTTP", statement = "HTTP request handling.", uses = [ref.component("storage")] }
ael.Component("storage") { title = "Storage", statement = "Write-ahead log storage.", forbids = [ref.component("http")] }
ael.Operation(ref.component("storage"), "append") { title = "Append", statement = "Append an entry to the WAL." }
impl.Bind(ref.component("http")) { code = [impl.glob("src/http/**")] }
impl.Bind(ref.component("storage")) { code = [impl.glob("src/storage/**")] }
impl.Bind(ref.component("storage").operation("append")) {
    code = [impl.symbol("append", file="src/storage/wal.ts")]
    verifiers = [impl.file("src/storage/wal.test.ts")]
}
impl.Bind(ref.component("http")) { verifiers = [impl.file("src/http/routes.test.ts")] }