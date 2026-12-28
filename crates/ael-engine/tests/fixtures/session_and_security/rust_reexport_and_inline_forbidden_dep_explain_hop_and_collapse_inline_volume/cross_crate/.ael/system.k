import ael
import ael.impl
import ael.ref


ael.Component("core") { title = "Fixture", statement = "Core facade root.", uses = [ref.component("core_internal")] }
ael.Component("core_internal") { title = "Fixture", statement = "Core internals." }
ael.Component("app") { title = "Fixture", statement = "App surface.", forbids = [ref.component("core")] }
impl.Bind(ref.component("core")) { code = [impl.glob("crates/core-x/src/lib.rs")] }
impl.Bind(ref.component("core_internal")) { code = [impl.glob("crates/core-x/src/internal.rs")] }
impl.Bind(ref.component("app")) { code = [impl.glob("crates/app/src/**")] }
