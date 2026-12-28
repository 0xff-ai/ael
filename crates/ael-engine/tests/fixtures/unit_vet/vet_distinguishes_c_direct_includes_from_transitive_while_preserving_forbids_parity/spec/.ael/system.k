import ael
import ael.impl
import ael.ref


ael.Component("app") {
    title = "App"
    statement = "Application entrypoint."
    uses = [ref.component("umbrella")]
    forbids = [ref.component("base")]
}
ael.Component("umbrella") {
    title = "Umbrella"
    statement = "Shared umbrella header."
    uses = [ref.component("base")]
}
ael.Component("base") {
    title = "Base"
    statement = "Low-level base."
}

impl.Bind(ref.component("app")) { code = [impl.glob("src/app/**")] }
impl.Bind(ref.component("umbrella")) { code = [impl.glob("src/umbrella/**")] }
impl.Bind(ref.component("base")) { code = [impl.glob("src/base/**")] }
