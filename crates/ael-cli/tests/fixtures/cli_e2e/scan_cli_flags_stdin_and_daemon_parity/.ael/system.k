import ael
import ael.impl
import ael.ref


ael.Component("config") { title = "Config", statement = "Config." }
ael.Component("admin") { title = "Admin", statement = "Admin.", uses = [ref.component("config")] }
ael.Operation(ref.component("config"), "reload") { title = "Reload", statement = "Reload." }
impl.Bind(ref.component("config")) { code = [impl.glob("src/config/**")] }
impl.Bind(ref.component("admin")) { code = [impl.file("src/admin.rs"), impl.file("src/lib.rs")] }
impl.Bind(ref.component("config").operation("reload")) { code = [impl.symbol("reload")] }
