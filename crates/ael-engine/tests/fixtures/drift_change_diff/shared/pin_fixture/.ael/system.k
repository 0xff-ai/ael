import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core." }
ael.Operation(ref.component("core"), "run") { title = "Fixture", statement = "Run.", preserves = [ref.invariant("safe")] }
ael.Invariant("safe") {
    category = "safety", title = "Fixture", statement = "Safe.", scope = [ref.component("core")]
}
impl.Bind(ref.component("core")) { code = [impl.glob("src/**"), impl.file("src/data.txt"), impl.symbol("run", file = "src/lib.rs")] }
impl.Bind(ref.component("core").operation("run")) { code = [impl.symbol("run", file = "src/lib.rs")] }
impl.Bind(ref.invariant("safe")) { verifiers = [impl.symbol("tests::spec::run_is_safe"), impl.file("proofs/safe.tla"), impl.label("guard")] }
