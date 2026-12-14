import ael
import ael.ref
import overlay

overlay.Add {
    entity = ael.Component("hierarchical_form") {
        title = "Hierarchical KCL authoring"
        parent = ref.component("ael_kcl")
        statement = "Derives qualified identifiers from ownership and lowers typed nested records into canonical declarations."
        uses = [ref.component("canonical_form")]
    }
}
