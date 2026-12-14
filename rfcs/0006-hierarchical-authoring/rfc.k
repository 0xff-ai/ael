import packs.rfc
import ael.ref

rfc.Proposal("hierarchical_authoring") {
    title = "Hierarchical KCL authoring"
    abstract = "Let authors group explicitly typed declarations by ownership and resolve references through a typed catalog."
    affects = [ref.component("ael_kcl")]
    depends_on = ["0004","0005"]
}
