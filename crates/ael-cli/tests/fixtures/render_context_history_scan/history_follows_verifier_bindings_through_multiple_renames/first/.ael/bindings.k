import ael.impl
import ael.ref

impl.Bind(ref.component("first")) {
    verifiers = [impl.file("tests/store.rs")]
}
