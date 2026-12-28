import ael
import ael.impl
import ael.ref


ael.Component("adapter") { title = "Fixture", statement = "Runtime-specific adapter bindings." }
impl.Bind(ref.component("adapter")) { code = [impl.glob("src/adapter/**")] }
ael.Component("plugins") {
    title = "Fixture", statement = "Runtime-portable plugin tree."
    forbids = [ael.Forbid(ref.component("adapter")) { reason = "Keep plugins portable." }]
}
impl.Bind(ref.component("plugins")) { code = [impl.glob("src/plugins/**")] }
ael.Component("auth_plugins") {
    parent = ref.component("plugins")
    title = "Fixture", statement = "Authentication plugins matching the *-auth convention."
}
impl.Bind(ref.component("auth_plugins")) { code = [impl.glob("src/plugins/*-auth/**")] }
