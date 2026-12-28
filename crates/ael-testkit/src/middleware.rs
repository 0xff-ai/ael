//! Shared middleware workspace for contract projection and rendering tests.
use std::path::Path;

use crate::TestRepo;

pub const AUTH: &str = "src/middleware/bearer-auth/index.ts";
pub const AUTH_TEST: &str = "src/middleware/bearer-auth/index.test.ts";
pub const HMAC: &str = "src/middleware/hmac-auth/index.ts";

#[must_use]
pub fn middleware_repo() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("contract_fixture", &[])
        .copy_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/middleware"));
    repo
}

#[must_use]
pub fn scope_repo() -> TestRepo {
    let repo = TestRepo::non_git();
    repo.with_kcl_mod("scope_fixture", &[])
        .copy_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/scope"));
    repo
}
