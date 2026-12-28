import ael
import ael.impl
import ael.ref
ael.Component("fixture") { title = "Fixture", statement = "Schedules ticks." }
ael.Operation(ref.component("fixture"), "tick") { title = "Tick", statement = "Run a tick." }
impl.Bind(ref.component("fixture")) { code = [impl.glob("src/**")] }
impl.Bind(ref.component("fixture").operation("tick")) {
    code = [impl.file("src/lib.rs")]
}
