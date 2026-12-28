import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
ael.Operation(ref.component("core"), "run") {
title = "Fixture", statement = "Run."
preserves = [ref.invariant("run_rule")]
}
impl.Bind(ref.component("core").operation("run")) {
code = [impl.symbol("run")]
verifiers = [impl.file("tests/run.rs")]
}
ael.Invariant("core_rule") {
title = "Fixture", statement = "Core stays consistent."
scope = [ref.component("core")]
}
impl.Bind(ref.invariant("core_rule")) { verifiers = [impl.file("tests/core_rule.rs")] }
ael.Invariant("run_rule") {
title = "Fixture", statement = "Run is idempotent."
scope = [ref.component("core").operation("run")]
}
ael.Constraint("run_limit") {
category = "resource"
title = "Fixture", statement = "Run stays under a second."
scope = [ref.component("core").operation("run")]
}
ael.Decision("run_design") {
title = "Fixture", statement = "Run in one pass."
rationale = "Simpler."
affects = [ref.component("core").operation("run")]
}
