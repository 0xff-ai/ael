//! Stateful warm-vs-cold parity tests for [`Engine`] and [`SharedEngineCache`].
//!
//! Closes the verification gap noted in `.ael/engine/engine.k` ("compare all diagnostics for a
//! cold and a reused session after concurrent source and spec edits").

use ael_engine::{
    CheckOptions, DiffTarget, Engine, EngineConfig, EngineResult, ErrorCode, GitRev,
    SharedEngineCache,
};
use ael_testkit::{TestRepo, kcl};
use hegel::{Database, TestCase, generators as gs};
use serde::Serialize;
use serde_json::Value;

use super::index_config::configure;
use crate::open_engine;

const API_FILE: &str = "crates/api/src/lib.rs";
const PUBLIC_FILE: &str = "crates/public/src/lib.rs";
const PUBLIC_EXTRA: &str = "crates/public/src/extra.rs";
const SECRET_FILE: &str = "crates/secret/src/lib.rs";
const UNOWNED_FILE: &str = "unowned/helper.rs";
const FIXTURE_FILE: &str = "fixtures/gen.rs";
const FIXTURE_MANIFEST: &str = "fixtures/Cargo.toml";

const KEY_FILES: [&str; 5] = [
    API_FILE,
    PUBLIC_FILE,
    SECRET_FILE,
    UNOWNED_FILE,
    FIXTURE_FILE,
];

#[derive(Clone, Copy, Debug)]
struct ApiState {
    forbidden_import: bool,
    mutated_sig: bool,
    mutated_label: bool,
    has_verifier: bool,
}

impl Default for ApiState {
    fn default() -> Self {
        Self {
            forbidden_import: false,
            mutated_sig: false,
            mutated_label: false,
            has_verifier: true,
        }
    }
}

impl ApiState {
    fn render(self) -> String {
        let (secret_use, secret_call) = if self.forbidden_import {
            ("use secret::read_secret;\n", " + read_secret()")
        } else {
            ("", "")
        };
        let param_type = if self.mutated_sig { "i64" } else { "i32" };
        let label_body = if self.mutated_label {
            "    if x > 0 {\n        // @ael-label guard_gate\n        let checked = format_ok(x);\n        return checked;\n    }\n    0"
        } else {
            "    // @ael-label guard_gate\n    let checked = format_ok(x);\n    checked"
        };
        let verifier = if self.has_verifier {
            "\n#[cfg(test)]\nmod tests {\n    use super::handle;\n\n    #[test]\n    fn verifies_guard() {\n        assert_eq!(handle(1), 1);\n    }\n}\n"
        } else {
            ""
        };
        format!(
            "use public::format_ok;\n{secret_use}\npub fn handle(x: {param_type}) -> i32 {{\n{label_body}{secret_call}\n}}\n{verifier}"
        )
    }
}

#[derive(Clone, Copy, Debug, Default)]
enum PublicGlob {
    #[default]
    CrateRoot,
    SrcOnly,
    Missing,
}

impl PublicGlob {
    fn as_str(self) -> &'static str {
        match self {
            Self::CrateRoot => "crates/public/**",
            Self::SrcOnly => "crates/public/src/**",
            Self::Missing => "crates/missing/**",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
enum SpecFault {
    #[default]
    None,
    GraphError,
    KclSyntaxError,
}

#[derive(Clone, Copy, Debug)]
struct SpecState {
    forbid_secret: bool,
    public_glob: PublicGlob,
    fault: SpecFault,
}

impl Default for SpecState {
    fn default() -> Self {
        Self {
            forbid_secret: true,
            public_glob: PublicGlob::CrateRoot,
            fault: SpecFault::None,
        }
    }
}

impl SpecState {
    fn render(self) -> String {
        if matches!(self.fault, SpecFault::KclSyntaxError) {
            return "import ael\nael.Component(\n".to_owned();
        }
        let forbids = if self.forbid_secret {
            r#"forbids = [ref.component("secret")]"#
        } else {
            ""
        };
        let uses_ghost = if matches!(self.fault, SpecFault::GraphError) {
            r#"uses = [ref.component("ghost")]"#
        } else {
            ""
        };
        let public_glob = self.public_glob.as_str();
        kcl(&format!(
            r#"ael.Component("api") {{
    title = "API"
    statement = "Handles public requests."
    {forbids}
    {uses_ghost}
}}
ael.Component("public") {{
    title = "Public"
    statement = "Shared formatting utilities."
}}
ael.Component("secret") {{
    title = "Secret"
    statement = "Restricted internal helpers."
}}
ael.Operation(ref.component("api"), "handle") {{
    title = "Handle"
    statement = "Handles a single request."
    preserves = [ref.invariant("guard")]
}}
ael.Invariant("guard") {{
    category = "safety"
    title = "Guard"
    statement = "Requests must pass guard check."
    scope = [ref.component("api")]
}}
impl.Bind(ref.component("api")) {{ owns = [impl.glob("crates/api/**")] }}
impl.Bind(ref.component("public")) {{ owns = [impl.glob("{public_glob}")] }}
impl.Bind(ref.component("secret")) {{ owns = [impl.glob("crates/secret/**")] }}
impl.Bind(ref.component("api").operation("handle")) {{
    code = [impl.symbol("handle", file = "{API_FILE}")]
}}
impl.Bind(ref.invariant("guard")) {{
    verified_by = [
        impl.label("guard_gate")
        impl.symbol("verifies_guard", file = "{API_FILE}")
    ]
}}"#
        ))
    }
}

#[derive(Clone, Copy, Debug)]
enum IgnoreMode {
    None,
    Fixtures,
    Secret,
    Both,
}

impl IgnoreMode {
    fn apply(self, repo: &TestRepo) {
        match self {
            Self::None => {
                repo.with_kcl_mod("repo", &[]);
            }
            Self::Fixtures => configure(repo, r#"ignore = ["fixtures/**"]"#),
            Self::Secret => configure(repo, r#"ignore = ["crates/secret/**"]"#),
            Self::Both => configure(repo, r#"ignore = ["fixtures/**", "crates/secret/**"]"#),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum ExtraFile {
    Unowned,
    OwnedPublic,
    Fixture,
    FixtureManifest,
}

impl ExtraFile {
    fn spec(self) -> (&'static str, &'static str) {
        match self {
            Self::Unowned => (UNOWNED_FILE, "pub fn stray() -> i32 { 0 }\n"),
            Self::OwnedPublic => (PUBLIC_EXTRA, "pub fn extra() -> i32 { 2 }\n"),
            Self::Fixture => (FIXTURE_FILE, "pub fn broken(\n"),
            Self::FixtureManifest => (FIXTURE_MANIFEST, "[package\nbroken =\n"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Mutation {
    EditApi(ApiState),
    ToggleFile(ExtraFile, bool),
    EditSystemSpec(SpecState),
    EditIgnore(IgnoreMode),
    Pin,
    Commit,
}

#[derive(Clone, Copy, Debug)]
struct Step {
    mutation: Mutation,
    allow_spec_edit: bool,
}

fn setup_repo() -> (TestRepo, GitRev) {
    let mut repo = TestRepo::new();
    repo.with_kcl_mod("repo", &[])
        .spec("system.k", &SpecState::default().render());
    fixture!(
        repo,
        "Cargo.toml" => "[workspace]\nmembers = [\"crates/*\"]\n",
        "crates/api/Cargo.toml" => "[package]\nname = \"api\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\npublic = { path = \"../public\" }\nsecret = { path = \"../secret\" }\n",
        "crates/public/Cargo.toml" => "[package]\nname = \"public\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        "crates/secret/Cargo.toml" => "[package]\nname = \"secret\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        API_FILE => &ApiState::default().render(),
        PUBLIC_FILE => "pub fn format_ok(x: i32) -> i32 { x }\n",
        SECRET_FILE => "pub fn read_secret() -> i32 { 7 }\n",
    );
    open_engine(&repo).pin().expect("initial pin succeeds");
    let base = GitRev::parse(repo.commit("initial baseline")).unwrap();
    (repo, base)
}

fn apply_mutation(repo: &mut TestRepo, warm: &mut Engine, mutation: Mutation) {
    match mutation {
        Mutation::EditApi(state) => {
            repo.write(API_FILE, &state.render());
        }
        Mutation::ToggleFile(file, present) => {
            let (path, body) = file.spec();
            if present {
                repo.write(path, body);
            } else {
                repo.remove(path);
            }
        }
        Mutation::EditSystemSpec(state) => {
            repo.spec("system.k", &state.render());
        }
        Mutation::EditIgnore(mode) => mode.apply(repo),
        Mutation::Pin => {
            // Pin may refuse when the spec or anchors are invalid; parity check validates both
            // warm and cold against whatever `.ael/ael.pins` remains on disk.
            let _ = warm.pin();
        }
        Mutation::Commit => {
            repo.commit("stateful step");
        }
    }
}

fn comparable<T: Serialize>(res: EngineResult<T>) -> Result<Value, ErrorCode> {
    match res {
        Ok(value) => Ok(serde_json::to_value(value).expect("report serializes")),
        Err(err) => Err(err.code()),
    }
}

fn assert_parity_for(
    label: &str,
    repo: &TestRepo,
    warm: &mut Engine,
    base: &GitRev,
    allow_spec_edit: bool,
) {
    let mut cold = open_engine(repo);
    let key_files: Vec<String> = KEY_FILES.iter().map(|s| (*s).to_owned()).collect();
    let check_opts = CheckOptions {
        base: Some(base.clone()),
        allow_spec_edit,
        ..CheckOptions::default()
    };
    let inc_opts = CheckOptions {
        incremental: true,
        ..check_opts.clone()
    };

    assert_eq!(
        comparable(warm.check(&check_opts)),
        comparable(cold.check(&check_opts)),
        "{label}: check(allow_spec_edit={allow_spec_edit}) mismatch"
    );
    assert_eq!(
        comparable(warm.check(&inc_opts)),
        comparable(cold.check(&inc_opts)),
        "{label}: incremental check(allow_spec_edit={allow_spec_edit}) mismatch"
    );
    assert_eq!(
        comparable(warm.diff(base, &DiffTarget::Worktree)),
        comparable(cold.diff(base, &DiffTarget::Worktree)),
        "{label}: diff mismatch"
    );
    assert_eq!(
        comparable(warm.edit_contracts(&key_files)),
        comparable(cold.edit_contracts(&key_files)),
        "{label}: edit_contracts mismatch"
    );
}

fn pick<T: Copy>(tc: &TestCase, items: &[T]) -> T {
    items[tc.draw(gs::integers::<usize>().max_value(items.len() - 1))]
}

fn draw_bool(tc: &TestCase) -> bool {
    pick(tc, &[false, true])
}

fn draw_step(tc: &TestCase) -> Step {
    let mutation = match tc.draw(gs::integers::<usize>().max_value(5)) {
        0 => Mutation::EditApi(ApiState {
            forbidden_import: draw_bool(tc),
            mutated_sig: draw_bool(tc),
            mutated_label: draw_bool(tc),
            has_verifier: draw_bool(tc),
        }),
        1 => Mutation::ToggleFile(
            pick(
                tc,
                &[
                    ExtraFile::Unowned,
                    ExtraFile::OwnedPublic,
                    ExtraFile::Fixture,
                    ExtraFile::FixtureManifest,
                ],
            ),
            draw_bool(tc),
        ),
        2 => Mutation::EditSystemSpec(SpecState {
            forbid_secret: draw_bool(tc),
            public_glob: pick(
                tc,
                &[
                    PublicGlob::CrateRoot,
                    PublicGlob::SrcOnly,
                    PublicGlob::Missing,
                ],
            ),
            fault: pick(
                tc,
                &[
                    SpecFault::None,
                    SpecFault::GraphError,
                    SpecFault::KclSyntaxError,
                ],
            ),
        }),
        3 => Mutation::EditIgnore(pick(
            tc,
            &[
                IgnoreMode::None,
                IgnoreMode::Fixtures,
                IgnoreMode::Secret,
                IgnoreMode::Both,
            ],
        )),
        4 => Mutation::Pin,
        _ => Mutation::Commit,
    };
    Step {
        mutation,
        allow_spec_edit: draw_bool(tc),
    }
}

#[hegel::test(database = Database::Disabled, test_cases = 25)]
fn warm_and_cold_engines_stay_in_parity_across_mixed_edits(tc: TestCase) {
    let step_count = 3 + tc.draw(gs::integers::<usize>().max_value(3));
    let steps: Vec<Step> = (0..step_count).map(|_| draw_step(&tc)).collect();

    let (mut repo, base) = setup_repo();
    let mut warm = open_engine(&repo);
    assert_parity_for("baseline", &repo, &mut warm, &base, false);

    for (idx, step) in steps.iter().enumerate() {
        apply_mutation(&mut repo, &mut warm, step.mutation);
        let label = format!("step {idx} ({:?})", step.mutation);
        assert_parity_for(&label, &repo, &mut warm, &base, step.allow_spec_edit);
    }
}

#[test]
fn shared_engine_cache_stays_in_parity_across_alternating_sessions() {
    use Mutation::*;
    let (mut repo, base) = setup_repo();
    let shared = SharedEngineCache::new();
    let mut a = Engine::with_shared_cache(EngineConfig::new(repo.root()), shared.clone()).unwrap();
    let mut b = Engine::with_shared_cache(EngineConfig::new(repo.root()), shared).unwrap();

    let steps = [
        (
            EditApi(ApiState {
                forbidden_import: true,
                mutated_sig: true,
                ..ApiState::default()
            }),
            false,
        ),
        (ToggleFile(ExtraFile::Fixture, true), false),
        (ToggleFile(ExtraFile::FixtureManifest, true), false),
        (EditIgnore(IgnoreMode::Fixtures), true),
        (
            EditSystemSpec(SpecState {
                forbid_secret: false,
                public_glob: PublicGlob::Missing,
                fault: SpecFault::None,
            }),
            false,
        ),
        (
            EditSystemSpec(SpecState {
                fault: SpecFault::KclSyntaxError,
                ..SpecState::default()
            }),
            true,
        ),
        (EditSystemSpec(SpecState::default()), true),
        (
            EditApi(ApiState {
                mutated_label: true,
                has_verifier: false,
                ..ApiState::default()
            }),
            true,
        ),
        (Commit, true),
        (Pin, false),
        (EditIgnore(IgnoreMode::Both), true),
        (EditIgnore(IgnoreMode::None), true),
    ];

    assert_parity_for("shared baseline", &repo, &mut a, &base, false);
    for (idx, (mutation, allow_spec_edit)) in steps.into_iter().enumerate() {
        let active = if idx % 2 == 0 { &mut b } else { &mut a };
        apply_mutation(&mut repo, active, mutation);
        let label = format!(
            "shared step {idx} (engine {}, {mutation:?})",
            if idx % 2 == 0 { "b" } else { "a" }
        );
        assert_parity_for(&label, &repo, active, &base, allow_spec_edit);
    }
}
