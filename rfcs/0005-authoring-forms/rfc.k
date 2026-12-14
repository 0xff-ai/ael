import packs.rfc
import ael.ref

rfc.Proposal("authoring_forms") {
    title = "Canonical and authoring forms"
    abstract = "Normalize KCL and JSON into one canonical KCL representation before building the semantic graph."
    affects = [ref.component("ael_kcl"), ref.component("ael_model")]
}
