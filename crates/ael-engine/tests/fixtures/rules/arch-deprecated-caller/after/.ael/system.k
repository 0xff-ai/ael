import ael
import ael.impl
import ael.ref

ael.Component("old") { title = "Old", statement = "Deprecated component." }
ael.Component("caller") { title = "Caller", statement = "New caller.", uses = [ref.component("old")] }
