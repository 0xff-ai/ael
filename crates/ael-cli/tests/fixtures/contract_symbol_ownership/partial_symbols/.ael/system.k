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
        impl.file("src/exact.rs", purpose = "Owned by exact file claim."),
        impl.symbol("claimed", file = "src/shared.ts", purpose = "Claims one symbol."),
        impl.symbol("only", file = "src/full.ts", purpose = "Claims the whole file."),
    ]
}
impl.Bind(ref.component("secret")) { code = [impl.glob("src/secret/**")] }
