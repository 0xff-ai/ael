import ael
import ael.impl

ael.Component("app") {
    title = "App"
    statement = "Application code."
    binds = [impl.Bind {code = [impl.Glob("src/app/**")]}]
}
