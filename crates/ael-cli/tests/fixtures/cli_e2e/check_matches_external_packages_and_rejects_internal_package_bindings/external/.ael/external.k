import ael
import ael.impl
import ael.ref

ael.Component("node_fs") {
    title = "Node filesystem"
    statement = "Node's filesystem module."
    external = True
}
ael.Component("adapter") {
    title = "Adapter"
    statement = "Runs without filesystem access."
    forbids = [ref.component("node_fs")]
}
impl.Bind(ref.component("node_fs")) { code = [impl.package("node:fs"), impl.package("fs")] }
impl.Bind(ref.component("adapter")) { code = [impl.glob("src/adapter/**")] }
