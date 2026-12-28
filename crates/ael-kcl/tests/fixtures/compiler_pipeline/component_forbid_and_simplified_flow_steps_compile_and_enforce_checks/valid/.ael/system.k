import ael
import ael.ref

ael.Constraint("layering") {
    category = "platform"
    title = "Fixture", statement = "Core never depends on edge."
    scope = [ref.component("core")]
}

ael.Component("edge") {
    title = "Fixture", statement = "HTTP edge layer."
}

ael.Component("core") {
    title = "Fixture", statement = "Pure core domain."
    forbids = [
        ael.Forbid(ref.component("edge")) {
            per = [ref.constraint("layering")]
            reason = "Prevents circular layering."
        }
    ]
}

ael.Operation(ref.component("core"), "apply") {
    title = "Fixture", statement = "Apply domain command."
}

ael.Flow("request_pipeline") {
    mode = "pipeline"
    title = "Fixture", statement = "End-to-end request flow."
    steps = [
        ael.Step(ref.component("edge")) {
            action = "Parses HTTP payload and authenticates caller."
        }
        ref.component("core").operation("apply")
        "Emits structured audit log."
    ]
}
