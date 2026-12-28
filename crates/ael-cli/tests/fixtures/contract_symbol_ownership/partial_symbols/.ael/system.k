import ael
import ael.impl
import ael.ref

ael.Component("auth") {
    title = "Auth", statement = "Authentication.",
    forbids = [ref.component("secret")]
}
ael.Component("secret") { title = "Secret", statement = "Private data." }
impl.Bind(ref.component("auth")) {
    code = [
        impl.File("src/exact.rs") {purpose = "Owned by exact file claim."},
        impl.Symbol("claimed") {purpose = "Claims one symbol."},
        impl.Symbol("only") {purpose = "Claims the whole file."},
    ]
}
impl.Bind(ref.component("secret")) { code = [impl.Glob("src/secret/**")] }
