import packs.rfc
import ael.ref

rfc.Proposal("typed_relationships") {
    title = "Typed entities and relationships"
    abstract = "Give graph edges a common type, explicit endpoints and their own attributes while preserving domain extensions and implementation bindings."
    affects = [ref.component("ael_model"), ref.component("ael_kcl")]
}
