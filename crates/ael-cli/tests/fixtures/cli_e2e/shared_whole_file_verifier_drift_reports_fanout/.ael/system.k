import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Core", statement = "Core module." }
ael.Requirement("r1") { title = "R1", statement = "Requirement one." }
ael.Requirement("r2") { title = "R2", statement = "Requirement two." }
ael.Requirement("r3") { title = "R3", statement = "Requirement three." }
ael.Operation(ref.component("core"), "alpha") { title = "Alpha", statement = "Returns one." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
impl.Bind(ref.requirement("r1")) { verifiers = [impl.file("tests/suite.rs")] }
impl.Bind(ref.requirement("r2")) { verifiers = [impl.file("tests/suite.rs")] }
impl.Bind(ref.requirement("r3")) { verifiers = [impl.file("tests/suite.rs")] }
impl.Bind(ref.component("core").operation("alpha")) { code = [impl.symbol("alpha", file = "src/lib.rs")] }
