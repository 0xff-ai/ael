import ael
import ael.impl
import ael.ref


ael.Component("comp_a") {
    title = "A", statement = "Calls B through umbrella header."
    uses = [ael.Use(ref.component("comp_b")) { purpose = "Runtime call via server.h." }]
}
ael.Component("comp_b") { title = "B", statement = "B header." }
ael.Component("umbrella") { title = "Umbrella", statement = "Shared header." }
impl.Bind(ref.component("comp_a")) { code = [impl.glob("src/a.c")] }
impl.Bind(ref.component("comp_b")) { code = [impl.glob("src/b.h")] }
impl.Bind(ref.component("umbrella")) { code = [impl.glob("src/server.h")] }
