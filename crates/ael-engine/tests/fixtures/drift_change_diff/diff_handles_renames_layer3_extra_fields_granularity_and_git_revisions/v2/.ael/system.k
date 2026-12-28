import ael
import ael.impl
import ael.ref

ael.Component("alpha") {
    title = "Fixture", statement = "Alpha v2."
    visibility = "internal"
}
ael.Operation(ref.component("alpha"), "run") {
    title = "Run", statement = "Run."
}
impl.Bind(ref.component("alpha")) {
    code = [impl.glob("src/lib.rs")]
}
impl.Bind(ref.component("alpha").operation("run")) {
    code = [impl.symbol("run")]
}
