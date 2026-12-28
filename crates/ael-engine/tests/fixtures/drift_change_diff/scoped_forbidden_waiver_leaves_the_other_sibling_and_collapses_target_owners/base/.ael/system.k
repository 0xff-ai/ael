import ael
import ael.impl
import ael.ref


ael.Component("parent") {
    title = "Fixture", statement = "Parent.", forbids = [ael.Forbid(ref.component("target")) { per = [ref.decision("boundary")] }]
}
ael.Component("a") { title = "Fixture", statement = "A.", parent = ref.component("parent") }
ael.Component("b") { title = "Fixture", statement = "B.", parent = ref.component("parent") }
ael.Component("target") { title = "Fixture", statement = "Target." }
ael.Component("nested") { title = "Fixture", statement = "Nested.", parent = ref.component("target") }
ael.Decision("irrelevant") {
    title = "Fixture", statement = "gzip", rationale = "Reduce bandwidth.", affects = [ref.component("b")]
}
ael.Decision("boundary") {
    title = "Fixture", statement = "Isolate.", rationale = "Stay portable.", affects = [ref.component("parent")]
}
impl.Bind(ref.component("a")) { code = [impl.glob("src/caller.ts")] }
impl.Bind(ref.component("b")) { code = [impl.glob("src/caller.ts")] }
impl.Bind(ref.component("target")) { code = [impl.glob("src/vendor/**")] }
impl.Bind(ref.component("nested")) { code = [impl.glob("src/vendor/child.ts")] }
