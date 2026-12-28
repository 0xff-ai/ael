import ael
import ael.impl
import ael.ref


ael.Interface("format") {
    title = "Format", statement = "Reads previous messages.", mechanism = "api"
}
impl.Bind(ref.interface("format")) {
    code = [impl.file("wire.txt")]
    verifiers = [impl.file("tests/compat.rs")]
}
