import ael
import ael.impl
import ael.ref
ael.Component("fixture") { title = "Fixture", statement = "Runs ticks." }
ael.Operation(ref.component("fixture"), "tick") { title = "Tick", statement = "Run a tick." }
impl.Bind(ref.component("fixture")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("fixture").operation("tick")) {
    verifiers = [impl.symbol("replacer", "tests/test-utils.ts")]
    code = [impl.file("src/lib.rs")]
}
