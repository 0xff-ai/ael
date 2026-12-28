import ael
import ael.ref


ael.Component("storage") {
    title = "Fixture", statement = "Keep durable records on disk across restarts."
    rationale = "Clarity across subsystems."
}

ael.Assumption("disk_sync") {
    title = "Fixture", statement = "fsync is durable."
    if_broken = "Committed writes could vanish."
}

ael.Decision("use_wal") {
    title = "Fixture", statement = "Append-only WAL."
    rationale = "Crash recovery in O(log)."
    rejected_alternatives = {"in_place": "Torn writes on crash."}
    affects = [ref.component("storage")]
    assumes = [ref.assumption("disk_sync")]
}
