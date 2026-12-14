import ael
import ael.ref
import overlay

overlay.Add {
    entity = ael.Component("section_form") {
        title = "Experimental section notation"
        parent = ref.component("ael_kcl")
        statement = "Parses experimental section headers and relationship lines into the shared canonical form."
        uses = [ref.component("canonical_form")]
    }
}
