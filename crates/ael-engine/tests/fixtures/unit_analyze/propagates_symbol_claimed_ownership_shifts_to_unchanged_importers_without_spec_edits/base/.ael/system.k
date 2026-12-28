import ael
import ael.impl
import ael.ref


ael.Component("caller") { title = "Caller", statement = "Caller.", uses = [ref.component("providers")] }
ael.Component("providers") { title = "Providers", statement = "Providers." }
ael.Component("special") { title = "Special", statement = "Symbol-claimed component." }
impl.Bind(ref.component("caller")) { code = [impl.glob("src/caller.rs")] }
impl.Bind(ref.component("providers")) { code = [impl.glob("src/providers/**")] }
impl.Bind(ref.component("special")) { code = [impl.symbol("special_hook")] }
