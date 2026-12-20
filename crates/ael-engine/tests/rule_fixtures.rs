//! Dynamic on-disk diagnostic fixture corpus covering every rule in `Rule::ALL`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use ael_engine::{CheckOptions, DiffTarget, Engine, EngineConfig, GitRev};
use ael_model::{EntityKey, Rule, Severity, SourceLoc};
use ael_testkit::TestRepo;
use libtest_mimic::{Arguments, Failed, Trial};
use serde::Deserialize;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Check,
    Diff,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Expect {
    rule: Rule,
    #[serde(default)]
    mode: Mode,
    #[serde(default)]
    pin_base: bool,
    #[serde(default)]
    allow_spec_edit: bool,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    entity: Option<String>,
}

#[derive(Debug)]
struct Observed {
    rule: Rule,
    severity: Severity,
    entity: Option<EntityKey>,
    loc: Option<SourceLoc>,
}

impl Observed {
    fn from_parts(
        rule: Rule,
        severity: Severity,
        entity: Option<&EntityKey>,
        loc: Option<&SourceLoc>,
    ) -> Self {
        Self {
            rule,
            severity,
            entity: entity.cloned(),
            loc: loc.cloned(),
        }
    }
}

struct FixtureCase {
    dir_name: String,
    dir: PathBuf,
    expect: Expect,
}

fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rules")
}

fn load_cases(root: &Path) -> Vec<FixtureCase> {
    let mut entries: Vec<_> = fs::read_dir(root)
        .unwrap_or_else(|err| panic!("read {}: {err}", root.display()))
        .map(|entry| entry.expect("read fixture entry"))
        .filter(|entry| entry.file_type().expect("fixture entry type").is_dir())
        .collect();
    entries.sort_by_key(fs::DirEntry::file_name);

    entries
        .into_iter()
        .map(|entry| {
            let dir = entry.path();
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            let raw = fs::read_to_string(dir.join("expect.toml"))
                .unwrap_or_else(|err| panic!("read {dir_name}/expect.toml: {err}"));
            let expect: Expect = toml::from_str(&raw)
                .unwrap_or_else(|err| panic!("parse {dir_name}/expect.toml: {err}"));
            FixtureCase {
                dir_name,
                dir,
                expect,
            }
        })
        .collect()
}

fn matches_expect(diag: &Observed, expect: &Expect) -> bool {
    if diag.rule != expect.rule || diag.severity != expect.rule.default_severity() {
        return false;
    }
    if let Some(expected_file) = &expect.file {
        let actual_file = diag
            .loc
            .as_ref()
            .map(|loc| loc.file.to_string_lossy().replace('\\', "/"));
        if actual_file.as_deref() != Some(expected_file.as_str()) {
            return false;
        }
    }
    if let Some(expected_entity) = &expect.entity {
        let actual_entity = diag.entity.as_ref().map(ToString::to_string);
        if actual_entity.as_deref() != Some(expected_entity.as_str()) {
            return false;
        }
    }
    true
}

fn run_case(case: &FixtureCase) -> Result<(), Failed> {
    let expected_dir_name = case.expect.rule.as_str().replace('/', "-");
    if case.dir_name != expected_dir_name {
        return Err(Failed::from(format!(
            "fixture dir `{}` must match rule slug `{expected_dir_name}`",
            case.dir_name
        )));
    }

    let base_dir = case.dir.join("base");
    if !base_dir.is_dir() {
        return Err(Failed::from(format!(
            "{}: missing base/ directory",
            case.dir_name
        )));
    }
    let after_dir = case.dir.join("after");
    let has_after = after_dir.is_dir();
    let use_git = case.expect.mode == Mode::Diff || has_after || case.expect.pin_base;

    let mut repo = if use_git {
        TestRepo::new()
    } else {
        TestRepo::non_git()
    };
    repo.copy_dir(&base_dir);

    let mut engine = Engine::new(EngineConfig::new(repo.root()))
        .map_err(|err| Failed::from(format!("create engine: {err:#}")))?;

    if case.expect.pin_base {
        engine
            .pin()
            .map_err(|err| Failed::from(format!("pin base: {err:#}")))?;
    }
    let base_rev = use_git
        .then(|| {
            GitRev::parse(repo.commit("base"))
                .map_err(|err| Failed::from(format!("parse base rev: {err:#}")))
        })
        .transpose()?;
    if has_after {
        repo.copy_dir(&after_dir);
    }

    let diagnostics: Vec<Observed> = match case.expect.mode {
        Mode::Check => {
            let opts = CheckOptions {
                allow_spec_edit: case.expect.allow_spec_edit,
                ..Default::default()
            };
            let report = engine
                .check(&opts)
                .map_err(|err| Failed::from(format!("engine.check failed: {err:#}")))?;
            report
                .diagnostics()
                .iter()
                .map(|d| {
                    Observed::from_parts(d.rule, d.severity, d.entity.as_ref(), d.loc.as_ref())
                })
                .collect()
        }
        Mode::Diff => {
            let base = base_rev.expect("diff mode commits base");
            let report = engine
                .diff(&base, &DiffTarget::Worktree)
                .map_err(|err| Failed::from(format!("engine.diff failed: {err:#}")))?;
            report
                .drift_findings
                .iter()
                .map(|d| {
                    Observed::from_parts(d.rule, d.severity, d.entity.as_ref(), d.loc.as_ref())
                })
                .collect()
        }
    };

    if !diagnostics
        .iter()
        .any(|diag| matches_expect(diag, &case.expect))
    {
        return Err(Failed::from(format!(
            "expected {} ({:?}, file={:?}, entity={:?}), got:\n{diagnostics:#?}",
            case.expect.rule,
            case.expect.rule.default_severity(),
            case.expect.file,
            case.expect.entity
        )));
    }

    let unexpected_errors: Vec<_> = diagnostics
        .iter()
        .filter(|diag| diag.severity == Severity::Error && diag.rule != case.expect.rule)
        .collect();
    if !unexpected_errors.is_empty() {
        return Err(Failed::from(format!(
            "unexpected error diagnostic(s) for {}:\n{unexpected_errors:#?}",
            case.expect.rule
        )));
    }

    Ok(())
}

fn main() {
    let args = Arguments::from_args();
    let cases = load_cases(&fixtures_root());
    let covered: BTreeSet<Rule> = cases.iter().map(|case| case.expect.rule).collect();
    let total_cases = cases.len();

    let mut trials = Vec::with_capacity(total_cases + 1);
    for case in cases {
        let name = case.expect.rule.as_str().to_owned();
        trials.push(Trial::test(name, move || run_case(&case)));
    }

    trials.push(Trial::test("all_rules_covered", move || {
        let expected: BTreeSet<Rule> = Rule::ALL.into_iter().collect();
        let missing: Vec<_> = expected.difference(&covered).copied().collect();
        let extra: Vec<_> = covered.difference(&expected).copied().collect();
        if !missing.is_empty() || !extra.is_empty() || total_cases != Rule::ALL.len() {
            return Err(Failed::from(format!(
                "rule coverage mismatch: {total_cases} fixture dir(s) for {} rules; missing={missing:?}, extra={extra:?}",
                Rule::ALL.len()
            )));
        }
        Ok(())
    }));

    libtest_mimic::run(&args, trials).exit();
}
