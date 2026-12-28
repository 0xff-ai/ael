import ael
import ael.impl
import ael.ref

ael.Requirement("safe") { title = "Durability", statement = "Keep records." }
impl.Bind(ref.requirement("safe")) { gaps = [impl.Gap { reason = "Recovery pending" }] }