import ael
import ael.impl
import ael.ref

ael.Component("src_tree") {
    title = "Source Tree"
    statement = "Catch-all directory wrapper for src."
}
impl.Bind(ref.component("src_tree")) {
    code = [impl.glob("src/*")]
}

ael.Component("core") {
    title = "Core"
    parent = ref.component("src_tree")
    statement = "Core subsystem."
}
impl.Bind(ref.component("core")) {
    code = [impl.glob("src/core.rs")]
}

ael.Component("plugins") {
    title = "Plugins"
    statement = "Extensible plugin registry."
}
impl.Bind(ref.component("plugins")) {
    code = [impl.glob("src/plugins/**")]
}

ael.Component("auth_plugin") {
    title = "Auth Plugin"
    parent = ref.component("plugins")
    statement = "Authentication plugin."
}
impl.Bind(ref.component("auth_plugin")) {
    code = [impl.glob("src/plugins/auth.rs")]
}
