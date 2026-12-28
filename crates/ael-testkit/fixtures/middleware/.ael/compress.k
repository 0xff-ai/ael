
import ael
import ael.impl
import ael.ref

ael.Component("compress") {
parent = ref.component("middleware")
title = "Fixture", statement = "Sibling middleware."
}
impl.Bind(ref.component("compress")) { code = [impl.glob("src/middleware/compress/**")] }
ael.Operation(ref.component("compress"), "compress") { title = "Fixture", statement = "Run middleware." }
impl.Bind(ref.component("compress").operation("compress")) {
code = [impl.symbol("compress")]
verifiers = [impl.file("src/middleware/compress/index.test.ts")]
}
