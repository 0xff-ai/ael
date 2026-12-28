import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "Fixture", statement = "Component A.", forbids = [ref.component("b")], preserves = [ref.invariant("checked")] }
ael.Component("b") { title = "Fixture", statement = "Component B." }
ael.Invariant("checked") { category = "safety", title = "Fixture", statement = "Checked invariant.", scope = [ref.component("a")] }
impl.Bind(ref.component("a")) { code = [impl.glob("src/a.rs")] }
impl.Bind(ref.component("b")) { code = [impl.glob("src/b.rs")] }
impl.Bind(ref.invariant("checked")) { verifiers = [impl.symbol("test_checked")] }