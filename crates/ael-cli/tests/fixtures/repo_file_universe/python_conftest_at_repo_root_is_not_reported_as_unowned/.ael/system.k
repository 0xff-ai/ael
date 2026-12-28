import ael
import ael.impl
import ael.ref

ael.Component("app") {
    title = "App"
    statement = "Python app."
}
impl.Bind(ref.component("app")) { code = [impl.glob("src/app/**")] }
