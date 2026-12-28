import ael
import ael.ref
import ael.impl
import packs.security as security

ael.Component("core") { title = "Core", statement = "Runs jobs." }
impl.Bind(ref.component("core")) { code = [impl.glob("src/**")] }
security.Label(ref.component("core")) { privilege = "privileged" }