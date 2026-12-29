import ael
import ael.impl

ael.Extern("ext") {
    title = "External"
    statement = "Third-party service."
    binds = [impl.Bind {code = [impl.Glob("src/**")]}]
}
