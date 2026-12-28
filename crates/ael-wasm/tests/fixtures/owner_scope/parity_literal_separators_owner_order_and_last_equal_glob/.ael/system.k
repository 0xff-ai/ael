import ael
import ael.impl
import ael.ref

ael.Component("alpha") { title = "Alpha", statement = "All sources." }
ael.Component("beta") { title = "Beta", statement = "Nested sources." }
ael.Component("flat") { title = "Flat", statement = "Top level only." }
impl.Bind(ref.component("alpha")) { code = [impl.glob("ui/**")] }
impl.Bind(ref.component("beta")) {
    code = [impl.glob("ui/src/ael/a*i.ts"), impl.glob("ui/src/ael/a?i.ts"), impl.glob("ui/src/ael/[a]pi.ts"), impl.file("ui/src/ael/api.ts")]
}
impl.Bind(ref.component("flat")) { code = [impl.glob("ui/src/*.ts")] }
