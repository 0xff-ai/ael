import packs.rfc
import ael.ref

rfc.Proposal("rfc_process") {
    title = "A lightweight RFC process"
    abstract = "Give contributors one place to explain a proposed change, link affected entities and try out its architecture without changing live contracts."
    affects = [ref.component("ael_cli"), ref.component("ael_kcl")]
}
