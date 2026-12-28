import ael
import ael.ref
ael.Component("c") { title = "Fixture", statement = "C." }
ael.Measure("lat") { title = "Fixture", statement = "Latency.", scope = [ref.component("c")], unit = "ms" }
ael.Requirement("r_inf") {
title = "Fixture", statement = "Bounded."
bounds = [ael.Bound { measure = ref.measure("lat"), op = "<=", limit = 1e308 * 10 }]
}
