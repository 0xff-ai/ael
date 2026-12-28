import ael
import ael.impl
import ael.ref
import ext

ael.Component("worker") {
    title = "Fixture", statement = "Background worker."
    satisfies = [ref.requirement("fast")]
    preserves = [ref.invariant("safe")]
}

ext.WorkerOp(ref.component("worker"), "dispatch") {
    title = "Fixture", statement = "Dispatch queued worker task."
    retries = 3
}

impl.Bind(ref.component("worker")) {
    code = [impl.glob("src/core/**")]
}
