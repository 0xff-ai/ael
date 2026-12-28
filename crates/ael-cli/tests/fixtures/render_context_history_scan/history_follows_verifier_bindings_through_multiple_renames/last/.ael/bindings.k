import ael.impl
import ael.ref

impl.Bind(ref.component("last")) {
    verifiers = [impl.file("tests/store.rs")]
}
