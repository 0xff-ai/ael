import ael
import ael.impl
import ael.ref

ael.Constraint("portable_core") {
    title="Core", statement="Portable types.", category="platform", scope=[ref.component("middleware")]
}
ael.Component("middleware") { title="Middleware", statement="Portable.", forbids=[ref.component("adapter")] }
ael.Component("adapter") { title="Adapter", statement="Host." }
ael.Decision("adapter_boundary") {
    title="Boundary", statement="Host types stay in adapters."
    rationale="Middleware should run on every host."
    motivated_by=[ref.constraint("portable_core")], affects = [ref.component("adapter")]
}
impl.Bind(ref.component("middleware")) { code = [impl.glob("src/middleware.ts")] }
impl.Bind(ref.component("adapter")) { code = [impl.glob("src/adapter.ts")] }
