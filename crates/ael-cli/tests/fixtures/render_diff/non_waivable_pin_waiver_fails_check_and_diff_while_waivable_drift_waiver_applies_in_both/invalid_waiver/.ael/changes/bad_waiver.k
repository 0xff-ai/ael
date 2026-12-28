import ael.change
import ael.ref

change.Change("bad_waiver") {
    title = "Fixture", statement = "Try to waive verifier-modified."
    rationale = "Should be rejected."
    base = "HEAD"
    waivers = [
        change.Waiver { rule = "drift/verifier-modified", scope = [ref.invariant("checked")], reason = "Not allowed." }
    ]
}