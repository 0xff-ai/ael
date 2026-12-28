import ael
import ael.impl
import ael.ref

ael.Component("core") { title = "Core", statement = "Core." }
ael.Operation(ref.component("core"), "save") { title = "Save records", statement = "Save.", post = ["Persisted"] }
ael.Requirement("safe") { title = "Durability", statement = "Keep records." }
impl.Bind(ref.requirement("safe")) { verifiers = [impl.symbol("check_records"), impl.symbol("check_backup")] }
