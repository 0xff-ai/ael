import ael
import ael.impl
import ael.ref

ael.Component("standalone") {
    title = "Standalone"
    statement = "Third-party service."
    external = True
}
impl.Bind(ref.component("adapter")) { code = [impl.package("node:fs")] }
impl.Bind(ref.component("standalone")) { code = [impl.glob("src/**")] }
