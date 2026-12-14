import packs.rfc
import ael.ref

rfc.Proposal("canonical_metamodel") {
    title = "Canonical metamodel and TypeSpec"
    abstract = "Evaluate TypeSpec as a source of generated schemas while keeping KCL document semantics independently testable."
    affects = [ref.component("ael_kcl"), ref.component("ael_model")]
    depends_on = ["0005"]
}
