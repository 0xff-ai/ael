import ael
import ael.impl
import ael.ref

ael.Component("core") {
    title = "Fixture", statement = "Core component."
}

ael.Invariant("positive_output") {
    category = "safety"
    title = "Fixture", statement = "Guard check must protect critical update."
    scope = [ref.component("core")]
}

ael.Operation(ref.component("core"), "process") {
    title = "Fixture", statement = "Process input value."
    preserves = [ref.invariant("positive_output")]
}

impl.Bind(ref.component("core")) {
    code = [impl.glob("src/**")]
}

impl.Bind(ref.component("core").operation("process")) {
    code = [
        impl.file("config/settings.toml")
        impl.symbol("process", file = "src/lib.rs")
    ]
}

impl.Bind(ref.invariant("positive_output")) {
    verifiers = [impl.label("safety_barrier")]
}
