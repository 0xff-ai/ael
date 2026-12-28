import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Core", statement = "Core parent." }
ael.Component("core_sub") {
    title = "Core Sub", statement = "Nested child subsystem."
    parent = ref.component("core"), uses = [ref.component("axios")]
}
ael.Component("axios") { title = "Axios", statement = "External HTTP client.", external = True }
impl.Bind(ref.component("core")) { code = [impl.glob("src/core/**")] }
impl.Bind(ref.component("core_sub")) { code = [impl.glob("src/core/sub/**")] }
impl.Bind(ref.component("axios")) { code = [impl.package("axios")] }
