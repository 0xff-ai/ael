
import ael
import ael.impl
import ael.ref

ael.Component("csrf") {
parent = ref.component("middleware")
title = "Fixture", statement = "Sibling middleware."
}
impl.Bind(ref.component("csrf")) { code = [impl.glob("src/middleware/csrf/**")] }
ael.Operation(ref.component("csrf"), "csrf") { title = "Fixture", statement = "Run middleware." }
impl.Bind(ref.component("csrf").operation("csrf")) {
code = [impl.symbol("csrf")]
verifiers = [impl.file("src/middleware/csrf/index.test.ts")]
}
