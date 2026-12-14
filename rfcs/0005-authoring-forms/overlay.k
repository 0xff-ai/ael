import ael
import ael.ref
import overlay

overlay.Add {
    entity = ael.Component("canonical_form") {
        title = "Canonical and authoring forms"
        parent = ref.component("ael_kcl")
        statement = "Normalizes documents to canonical KCL and preserves source locations for each declaration."
    }
}

overlay.Patch(ref.component("ael_kcl")) {
    statement = "Hosts the canonical KCL representation, validates normalized documents and supplies the default authoring frontend."
}
