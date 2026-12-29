import ael
import ael.impl
import ael.ref

ael.Component("auth") {
    title = "Auth", statement = "Authentication.",
    forbids = [ref.Component("secret")]
    binds = [
        impl.Bind {
            code = [
                impl.File("src/exact.rs") {purpose = "Owned by exact file claim."},
                impl.Symbol("claimed") {purpose = "Claims one symbol."},
                impl.Symbol("only") {purpose = "Claims the whole file."},
            ]
        }
    ]
}
ael.Component("secret") {
    title = "Secret"
    statement = "Private data."
    binds = [impl.Bind {code = [impl.Glob("src/secret/**")]}]
}
