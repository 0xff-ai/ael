import ael
import ael.impl
import ael.ref

ael.Component("app") { title="App", statement="Caller.", forbids=[ref.component("sibling"),ref.component("http"),ref.component("serialization")] }
ael.Component("sibling") { title="Sibling", statement="Local client." }
ael.Component("http") { title="HTTP", statement="Remote client.", external=True }
ael.Component("serialization") { title="Serialization", statement="Encoding.", external=True }
impl.Bind(ref.component("app")) { code = [impl.glob("crates/app/**")] }
impl.Bind(ref.component("sibling")) { code = [impl.glob("crates/http_util/**")] }
impl.Bind(ref.component("http")) { code = [impl.package("http_util")] }
impl.Bind(ref.component("serialization")) { code = [impl.package("serde")] }