import ael
import ael.impl
import ael.ref
ael.Requirement("r") { title = "R", statement = "R." }
impl.Bind(ref.requirement("r")) { gaps = [impl.Gap { reason = " Missing " }] }
impl.Bind(ref.requirement("r")) { gaps = [impl.Gap { reason = "Missing" }] }
ael.Invariant("i") { title = "I", statement = "I.", scope = [ref.requirement("r")] }
