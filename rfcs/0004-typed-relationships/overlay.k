import ael
import ael.ref
import overlay

overlay.Add {
    entity = ael.Component("relationship_model") {
        title = "Typed entities and relationships"
        parent = ref.component("ael_model")
        statement = "Indexes typed relationships by source, target and base type while retaining extension attributes."
    }
}
