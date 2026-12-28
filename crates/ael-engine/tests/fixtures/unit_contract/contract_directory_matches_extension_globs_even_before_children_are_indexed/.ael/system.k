import ael
import ael.impl
import ael.ref

ael.Component("caller") {
title = "Fixture", statement = "Call application services."
forbids = [ref.component("callee")]
}
ael.Component("callee") { title = "Fixture", statement = "Provide an isolated service." }
impl.Bind(ref.component("caller")) { code = [impl.glob("src/*.ts")] }
