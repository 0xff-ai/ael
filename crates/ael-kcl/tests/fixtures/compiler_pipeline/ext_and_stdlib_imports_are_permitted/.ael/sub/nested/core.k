import ael
import ael.ref
import math
import ext

_unused = math.floor(1.5)

ext.OpExt(ref.component("svc"), "run") {
    title = "Fixture", statement = "Execute service loop."
}
