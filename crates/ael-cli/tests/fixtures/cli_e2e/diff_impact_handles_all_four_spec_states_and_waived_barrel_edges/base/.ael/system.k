import ael
import ael.impl
import ael.ref


ael.Component("app") { title = "App", statement = "App.", uses = [ref.component("util")], forbids = [ref.component("storage")] }
ael.Component("util") { title = "Util", statement = "Util." }
ael.Component("storage") { title = "Storage", statement = "Storage." }
impl.Bind(ref.component("app")) { code = [impl.file("src/app.ts")] }
impl.Bind(ref.component("util")) { code = [impl.file("src/barrel.ts"), impl.file("src/helper.ts")] }
impl.Bind(ref.component("storage")) { code = [impl.file("src/storage/one.ts")] }
