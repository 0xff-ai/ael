import ael
import ael.impl
import ael.ref


ael.Component("adapter") { title = "Fixture", statement = "Adapter." }
ael.Component("client") { title = "Fixture", statement = "Client." }
ael.Component("tooling") { title = "Fixture", statement = "Tooling." }
ael.Component("jsx") { title = "Fixture", statement = "JSX." }
ael.Component("jsx_runtime") {
parent = ref.component("jsx")
title = "Fixture", statement = "JSX runtime."
}
ael.Component("audit") { title = "Fixture", statement = "Audit hooks." }
impl.Bind(ref.component("audit")) { code = [impl.glob("src/middleware/bearer-auth/**")] }
ael.Component("crypto") { title = "Fixture", statement = "Crypto." }
ael.Component("middleware") {
title = "Fixture", statement = "Middleware."
preserves = [ref.invariant("all_middleware")]
uses = [ref.component("jsx")]
forbids = [
    ael.Forbid(ref.component("adapter")) { reason = "Middleware does not load adapters." }
    ref.component("client")
    ref.component("tooling")
]
}
impl.Bind(ref.component("middleware")) { code = [impl.glob("src/middleware/**")] }
ael.Component("auth_middleware") {
parent = ref.component("middleware")
title = "Fixture", statement = "Authentication middleware."
uses = [ref.component("crypto")]
forbids = [ref.component("jsx"), ref.component("client")]
}
impl.Bind(ref.component("auth_middleware")) {
code = [impl.glob("src/middleware/bearer-auth/**"), impl.symbol("authorize")]
}
ael.Operation(ref.component("auth_middleware"), "authorize") {
title = "Fixture", statement = "Validate the token."
pre = ["A token was supplied."]
post = ["Only valid tokens are accepted."]
errors = { invalid = "Invalid token." }
preserves = [ref.invariant("valid_token")]
}
impl.Bind(ref.component("auth_middleware").operation("authorize")) {
code = [impl.symbol("authorize")]
verifiers = [impl.file("src/middleware/bearer-auth/index.test.ts")]
}
ael.Invariant("valid_token") {
title = "Fixture", statement = "Reject invalid tokens."
scope = [ref.component("auth_middleware").operation("authorize")]
}
impl.Bind(ref.invariant("valid_token")) {
verifiers = [impl.file("src/middleware/bearer-auth/invariant.test.ts")]
}
ael.Invariant("jwt_algorithm_pinned_by_caller") {
title = "Fixture", statement = "The JWT caller pins an algorithm."
scope = [ref.component("auth_middleware")]
}
impl.Bind(ref.invariant("jwt_algorithm_pinned_by_caller")) {
verifiers = [impl.file("src/middleware/jwt/jwt.test.ts")]
}
ael.Invariant("all_middleware") {
title = "Fixture", statement = "Middleware honors ordering."
scope = [ref.component("middleware")]
}
impl.Bind(ref.invariant("all_middleware")) {
verifiers = [impl.file("src/middleware/compress/index.test.ts")]
}
ael.Decision("auth_tokens") {
title = "Token validation"
statement = "Use token validation."
rationale = "Authentication needs an explicit validation step."
affects = [ref.component("auth_middleware").operation("authorize")]
motivated_by = [ref.invariant("valid_token")]
}
ael.Decision("parent_only") {
title = "Fixture", statement = "Share the parent transport."
rationale = "Middleware shares the parent transport."
affects = [ref.component("middleware")]
}
ael.Flow("validate") {
mode = "pipeline"
title = "Fixture", statement = "Validate."
steps = [ref.component("auth_middleware").operation("authorize")]
}
ael.Flow("request") {
mode = "pipeline"
title = "Fixture", statement = "Handle a request."
steps = [ref.flow("validate")]
effects = { forbids = ["io"] }
}
