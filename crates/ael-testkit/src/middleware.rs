//! Shared middleware workspace for contract projection and rendering tests.
use crate::{TestRepo, kcl};

pub const AUTH: &str = "src/middleware/bearer-auth/index.ts";
pub const AUTH_TEST: &str = "src/middleware/bearer-auth/index.test.ts";
pub const HMAC: &str = "src/middleware/hmac-auth/index.ts";

#[must_use]
pub fn middleware_repo() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("contract_fixture", &[])
        .write(
            AUTH,
            "export function authorize(token: string): boolean { return !!token; }\n",
        )
        .write(
            AUTH_TEST,
            "import { authorize } from './index';\nauthorize('token');\n",
        )
        .write(
            "src/middleware/bearer-auth/extra.test.ts",
            "import './index';\n",
        )
        .write(
            "src/middleware/bearer-auth/invariant.test.ts",
            "import './index';\n",
        )
        .write("src/middleware/jwt/jwt.test.ts", "export {};\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("adapter") { title = "Fixture", statement = "Adapter." }
ael.Component("client") { title = "Fixture", statement = "Client." }
ael.Component("tooling") { title = "Fixture", statement = "Tooling." }
ael.Component("jsx") { title = "Fixture", statement = "JSX." }
ael.Component("jsx_runtime") {
parent = ref.Component("jsx")
title = "Fixture", statement = "JSX runtime."
}
ael.Component("audit") { title = "Fixture", statement = "Audit hooks." }
impl.Bind(ref.Component("audit")) { code = [impl.Glob("src/middleware/bearer-auth/**")] }
ael.Component("crypto") { title = "Fixture", statement = "Crypto." }
ael.Component("middleware") {
title = "Fixture", statement = "Middleware."
preserves = [ref.Invariant("all_middleware")]
uses = [ref.Component("jsx")]
forbids = [
    ref.Component("adapter", reason = "Middleware does not load adapters.")
    ref.Component("client")
    ref.Component("tooling")
]
}
impl.Bind(ref.Component("middleware")) { code = [impl.Glob("src/middleware/**")] }
ael.Component("auth_middleware") {
parent = ref.Component("middleware")
title = "Fixture", statement = "Authentication middleware."
uses = [ref.Component("crypto")]
forbids = [ref.Component("jsx"), ref.Component("client")]
}
impl.Bind(ref.Component("auth_middleware")) {
code = [impl.Glob("src/middleware/bearer-auth/**"), impl.Symbol("authorize")]
}
ael.Operation(ref.Component("auth_middleware"), "authorize") {
title = "Fixture", statement = "Validate the token."
pre = ["A token was supplied."]
post = ["Only valid tokens are accepted."]
errors = { invalid = "Invalid token." }
preserves = [ref.Invariant("valid_token")]
}
impl.Bind(ref.Component("auth_middleware").operation("authorize")) {
code = [impl.Symbol("authorize")]
verifiers = [impl.File("src/middleware/bearer-auth/index.test.ts")]
}
ael.Invariant("valid_token") {
title = "Fixture", statement = "Reject invalid tokens."
scope = [ref.Component("auth_middleware").operation("authorize")]
}
impl.Bind(ref.Invariant("valid_token")) {
verifiers = [impl.File("src/middleware/bearer-auth/invariant.test.ts")]
}
ael.Invariant("jwt_algorithm_pinned_by_caller") {
title = "Fixture", statement = "The JWT caller pins an algorithm."
scope = [ref.Component("auth_middleware")]
}
impl.Bind(ref.Invariant("jwt_algorithm_pinned_by_caller")) {
verifiers = [impl.File("src/middleware/jwt/jwt.test.ts")]
}
ael.Invariant("all_middleware") {
title = "Fixture", statement = "Middleware honors ordering."
scope = [ref.Component("middleware")]
}
impl.Bind(ref.Invariant("all_middleware")) {
verifiers = [impl.File("src/middleware/compress/index.test.ts")]
}
ael.Decision("auth_tokens") {
title = "Token validation"
statement = "Use token validation."
rationale = "Authentication needs an explicit validation step."
affects = [ref.Component("auth_middleware").operation("authorize")]
motivated_by = [ref.Invariant("valid_token")]
}
ael.Decision("parent_only") {
title = "Fixture", statement = "Share the parent transport."
rationale = "Middleware shares the parent transport."
affects = [ref.Component("middleware")]
}
ael.Flow("validate") {
mode = "pipeline"
title = "Fixture", statement = "Validate."
steps = [ref.Component("auth_middleware").operation("authorize")]
}
ael.Flow("request") {
mode = "pipeline"
title = "Fixture", statement = "Handle a request."
steps = [ref.Flow("validate")]
effects = { forbids = ["io"] }
}
"#),
        );
    for id in ["compress", "csrf", "cache"] {
        repo.write(
            &format!("src/middleware/{id}/index.ts"),
            &format!("export function {id}(): void {{}}\n"),
        )
        .write(
            &format!("src/middleware/{id}/index.test.ts"),
            "export function test_middleware(): void {}\n",
        )
        .spec(
            &format!("{id}.k"),
            &format!(
                r#"
import ael
import ael.impl
import ael.ref

ael.Component("{id}") {{
parent = ref.Component("middleware")
title = "Fixture", statement = "Sibling middleware."
}}
impl.Bind(ref.Component("{id}")) {{ code = [impl.Glob("src/middleware/{id}/**")] }}
ael.Operation(ref.Component("{id}"), "{id}") {{ title = "Fixture", statement = "Run middleware." }}
impl.Bind(ref.Component("{id}").operation("{id}")) {{
code = [impl.Symbol("{id}")]
verifiers = [impl.File("src/middleware/{id}/index.test.ts")]
}}
"#,
            ),
        );
    }
    repo
}

#[must_use]
pub fn scope_repo() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("scope_fixture", &[])
        .write("src/lib.rs", "pub fn run() {}\n")
        .write("src/helper.rs", "pub fn help() {}\n")
        .write("tests/core_rule.rs", "#[test]\nfn core_rule() {}\n")
        .write("tests/run.rs", "#[test]\nfn run() {}\n")
        .write("loose/free.rs", "pub fn free() {}\n")
        .spec(
            "system.k",
            &kcl(r#"
ael.Component("core") { title = "Fixture", statement = "Core." }
impl.Bind(ref.Component("core")) { code = [impl.Glob("src/**")] }
ael.Operation(ref.Component("core"), "run") {
title = "Fixture", statement = "Run."
satisfies = [ref.Requirement("run_limit")]
preserves = [ref.Invariant("run_rule")]
}
impl.Bind(ref.Component("core").operation("run")) {
code = [impl.Symbol("run")]
verifiers = [impl.File("tests/run.rs")]
}
ael.Invariant("core_rule") {
title = "Fixture", statement = "Core stays consistent."
scope = [ref.Component("core")]
}
impl.Bind(ref.Invariant("core_rule")) { verifiers = [impl.File("tests/core_rule.rs")] }
ael.Invariant("run_rule") {
title = "Fixture", statement = "Run is idempotent."
scope = [ref.Component("core").operation("run")]
}
ael.Requirement("run_limit") {
title = "Fixture", statement = "Users see a result within a second."
}
ael.Decision("run_design") {
title = "Fixture", statement = "Run in one pass."
rationale = "Simpler."
affects = [ref.Component("core").operation("run")]
}
"#),
        );
    repo
}
