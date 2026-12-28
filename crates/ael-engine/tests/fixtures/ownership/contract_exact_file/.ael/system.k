import ael
import ael.impl
import ael.ref

ael.Component("exact") { title = "Exact", statement = "Exact file owner." }
impl.Bind(ref.component("exact")) {
    code = [impl.File("src/exact.rs") {purpose = "Owned by exact file claim."}]
}
