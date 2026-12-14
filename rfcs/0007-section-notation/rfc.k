import packs.rfc
import ael.ref

rfc.Proposal("section_notation") {
    title = "Experimental section notation"
    abstract = "Evaluate a shallow section syntax against ordinary editing and review tasks using the same canonical output."
    affects = [ref.component("ael_kcl"), ref.component("ael_cli")]
    depends_on = ["0004","0005"]
}
