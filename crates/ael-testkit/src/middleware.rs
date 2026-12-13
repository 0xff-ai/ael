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
parent = ref.component("jsx")
title = "Fixture", statement = "JSX runtime."
}
ael.Component("audit") { title = "Fixture", statement = "Audit hooks." }
impl.Bind(ref.component("audit")) { owns = [impl.glob("src/middleware/bearer-auth/index.ts")] }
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
impl.Bind(ref.component("middleware")) { owns = [impl.glob("src/middleware/**")] }
ael.Component("auth_middleware") {
parent = ref.component("middleware")
title = "Fixture", statement = "Authentication middleware."
uses = [ref.component("crypto")]
forbids = [ref.component("jsx"), ref.component("client")]
}
impl.Bind(ref.component("auth_middleware")) {
owns = [impl.glob("src/middleware/bearer-auth/**")]
code = [impl.symbol("authorize")]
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
verified_by = [impl.file("src/middleware/bearer-auth/index.test.ts")]
}
ael.Invariant("valid_token") {
title = "Fixture", statement = "Reject invalid tokens."
scope = [ref.component("auth_middleware").operation("authorize")]
}
impl.Bind(ref.invariant("valid_token")) {
verified_by = [impl.file("src/middleware/bearer-auth/invariant.test.ts")]
}
ael.Invariant("jwt_algorithm_pinned_by_caller") {
title = "Fixture", statement = "The JWT caller pins an algorithm."
scope = [ref.component("auth_middleware")]
}
impl.Bind(ref.invariant("jwt_algorithm_pinned_by_caller")) {
verified_by = [impl.file("src/middleware/jwt/jwt.test.ts")]
}
ael.Invariant("all_middleware") {
title = "Fixture", statement = "Middleware honors ordering."
scope = [ref.component("middleware")]
}
impl.Bind(ref.invariant("all_middleware")) {
verified_by = [impl.file("src/middleware/compress/index.test.ts")]
}
ael.Decision("auth_tokens") {
title = "Token validation"
statement = "Use token validation."
rationale = "Authentication needs an explicit validation step."
governs = [ref.component("auth_middleware").operation("authorize")]
motivated_by = [ref.invariant("valid_token")]
}
ael.Decision("parent_only") {
title = "Fixture", statement = "Share the parent transport."
rationale = "Middleware shares the parent transport."
governs = [ref.component("middleware")]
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
parent = ref.component("middleware")
title = "Fixture", statement = "Sibling middleware."
}}
impl.Bind(ref.component("{id}")) {{ owns = [impl.glob("src/middleware/{id}/**")] }}
ael.Operation(ref.component("{id}"), "{id}") {{ title = "Fixture", statement = "Run middleware." }}
impl.Bind(ref.component("{id}").operation("{id}")) {{
code = [impl.symbol("{id}")]
verified_by = [impl.file("src/middleware/{id}/index.test.ts")]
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
impl.Bind(ref.component("core")) { owns = [impl.glob("src/**")] }
ael.Operation(ref.component("core"), "run") {
title = "Fixture", statement = "Run."
preserves = [ref.invariant("run_rule")]
}
impl.Bind(ref.component("core").operation("run")) {
code = [impl.symbol("run")]
verified_by = [impl.file("tests/run.rs")]
}
ael.Invariant("core_rule") {
title = "Fixture", statement = "Core stays consistent."
scope = [ref.component("core")]
}
impl.Bind(ref.invariant("core_rule")) { verified_by = [impl.file("tests/core_rule.rs")] }
ael.Invariant("run_rule") {
title = "Fixture", statement = "Run is idempotent."
scope = [ref.component("core").operation("run")]
}
ael.Constraint("run_limit") {
category = "resource"
title = "Fixture", statement = "Run stays under a second."
scope = [ref.component("core").operation("run")]
}
ael.Decision("run_design") {
title = "Fixture", statement = "Run in one pass."
rationale = "Simpler."
governs = [ref.component("core").operation("run")]
}
"#),
        );
    repo
}
