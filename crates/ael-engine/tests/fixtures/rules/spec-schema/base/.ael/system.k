import ael
import ael.impl
import ael.ref

ael.Component("a") { title = "A", statement = "Core component." }
ael.Invariant("c") { title = "C", statement = "Missing scope.", category = "consistency", scope = [] }
