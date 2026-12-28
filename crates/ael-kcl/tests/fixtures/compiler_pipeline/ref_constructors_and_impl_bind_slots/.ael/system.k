import ael
import ael.impl
import ael.ref

ael.Requirement("req_1") { title = "Fixture", statement = "Req 1." }
ael.Invariant("inv_1") {
    title = "Fixture", statement = "Inv 1."
    scope = [ref.component("auth")]
}
ael.Component("auth") {
    title = "Fixture", statement = "Auth service."
    satisfies = [ref.requirement("req_1")]
    preserves = [ref.invariant("inv_1")]
}
ael.Component("tanstack") {
    title = "Fixture", statement = "Client data cache."
    external = True
}
ael.State(ref.component("auth"), "tokens") {
    form = "store"
    title = "Fixture", statement = "Token store."
}
ael.Config(ref.component("auth"), "ttl") {
    values = ["60", "300"]
    default = "60"
    title = "Fixture", statement = "Token TTL seconds."
}
ael.Operation(ref.component("auth"), "issue") {
    title = "Fixture", statement = "Issue token."
    writes = [ref.component("auth").state("tokens")]
    when = [ael.ConfigGate { config = ref.component("auth").config("ttl"), any_of = ["60"] }]
}

impl.Bind(ref.component("auth").operation("issue")) {
    code = [
        impl.file("src/auth/issue.rs"),
        impl.file("src/auth/mod.rs"),
        impl.symbol("issue_token"),
        impl.symbol("sign_jwt", file = "src/auth/issue.rs"),
        impl.label("issue-entry"),
    ]
}

impl.Bind(ref.component("tanstack")) {
    code = [impl.package("@tanstack/react-query", purpose = "Client data cache")]
}

impl.Bind(ref.invariant("inv_1")) {
    verifiers = [
        impl.label("token-expiry"),
        impl.label("jwt-alg"),
        impl.symbol("test_issue_token"),
        impl.symbol("test_ttl", file = "tests/auth.rs"),
        impl.file("fuzz/corpus/jwt.bin"),
    ]
}
