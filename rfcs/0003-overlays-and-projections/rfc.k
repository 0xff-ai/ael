import packs.rfc
import ael.ref

rfc.Proposal("overlays_and_projections") {
    title = "Overlays and projections"
    abstract = "Compose explicit graph edits against a working specification and inspect structural consequences without touching its declarations."
    affects = [ref.component("ael_model"), ref.component("ael_engine"), ref.component("ael_kcl")]
}
