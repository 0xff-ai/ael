import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component.", satisfies = [ref.requirement("slo")] }
ael.Measure("latency") { title = "Latency", statement = "P99 latency.", scope = [ref.component("a")], unit = "ms" }
ael.Requirement("slo") {
    title = "SLO"
    statement = "Latency stays bounded."
    bounds = [ael.Bound { measure = ref.measure("latency"), op = "<=", limit = 100 }]
}
