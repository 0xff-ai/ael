import ael.impl
import ael.ref

impl.Bind(ref.component("middle")) {
    verifiers = [impl.file("tests/store.rs")]
}
