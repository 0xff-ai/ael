import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core component." }
ael.Invariant("inv_checked") { category = "safety", title = "Fixture", statement = "Proved.", scope = [ref.component("core")] }
ael.Operation(ref.component("core"), "op") { title = "Fixture", statement = "Op.", preserves = [ref.invariant("inv_checked")] }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.invariant("inv_checked")) { verifiers = [impl.symbol("tests::spec::test_invariant"), impl.file("proofs/inv.tla")] }
