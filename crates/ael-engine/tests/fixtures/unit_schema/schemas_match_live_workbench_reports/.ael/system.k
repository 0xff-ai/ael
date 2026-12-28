import ael
import ael.impl
import ael.ref

ael.Component("store") {
    title = "Fixture", statement = "Stores records."
}

impl.Bind(ref.component("store")) {
    code = [impl.glob("src/lib.rs"), impl.symbol("store", file = "src/lib.rs")]
}
