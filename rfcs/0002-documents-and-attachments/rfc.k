import packs.rfc
import ael.ref

rfc.Proposal("documents_and_attachments") {
    title = "Documents and attachments"
    abstract = "Keep the full argument in a readable file alongside typed references to examples and evidence."
    affects = [ref.component("ael_model"), ref.component("ael_engine")]
}
