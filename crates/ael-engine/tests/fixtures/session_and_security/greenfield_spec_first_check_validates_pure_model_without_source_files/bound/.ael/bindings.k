import ael.impl
import ael.ref

impl.Bind(ref.component("core")) { code = [impl.glob("src/core.rs"), impl.symbol("double", file = "src/core.rs")] }
impl.Bind(ref.invariant("pure_core")) { verifiers = [impl.symbol("computes_without_api", file = "src/core.rs")] }
