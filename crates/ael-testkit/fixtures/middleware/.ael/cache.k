
import ael
import ael.impl
import ael.ref

ael.Component("cache") {
parent = ref.component("middleware")
title = "Fixture", statement = "Sibling middleware."
}
impl.Bind(ref.component("cache")) { code = [impl.glob("src/middleware/cache/**")] }
ael.Operation(ref.component("cache"), "cache") { title = "Fixture", statement = "Run middleware." }
impl.Bind(ref.component("cache").operation("cache")) {
code = [impl.symbol("cache")]
verifiers = [impl.file("src/middleware/cache/index.test.ts")]
}
