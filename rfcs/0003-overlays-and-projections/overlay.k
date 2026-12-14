import ael
import ael.ref
import overlay

overlay.Add {
    entity = ael.Component("graph_projection") {
        title = "Overlays and projections"
        parent = ref.component("ael_model")
        statement = "Rebuilds a candidate graph from typed edits and reports competing writes before validation."
    }
}
