import ael
import ael.impl
import ael.ref
import ext

ael.Component("fixture") {
    title = "Fixture", statement = "Portable fixture."
}

ext.WorkerOp(ref.component("fixture"), "tick") {
    title = "Fixture", statement = "Run fixture tick."
}

impl.Bind(ref.component("fixture")) {
    code = [impl.glob("src/**")]
}

impl.Bind(ref.component("fixture").operation("tick")) {
    code = [
        impl.file("src/lib.rs")
        impl.symbol("tick", file = "src/lib.rs")
    ]
}
