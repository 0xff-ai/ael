//! Arguments of `ref.Component(...)`, `ref.Extern(...)` and `ref.Interface(...)` that describe one `Component.forbids` or
//! `Component.uses` entry.

use ael_kcl::load_workspace;
use ael_model::{EntityKey, Rule, Severity, SourceLoc, Workspace};
use ael_testkit::TestRepo;

const COMPONENTS: &str = r#"import ael
import ael.ref
import ael.impl

ael.Requirement("offline") { title = "Offline", statement = "Commands run without a network." }
ael.Invariant("layered") { category = "consistency", title = "Layered", statement = "Core never imports edge.", scope = [ref.Component("core")] }
ael.Decision("log_first") {
    title = "Log first", statement = "Writes reach the log before the API."
    rationale = "Recovery replays the log.", affects = [ref.Component("core")]
}
ael.Component("api") { title = "API", statement = "Serves requests." }
"#;

const KCL_MOD: &str =
    "[package]\nname = \"edge_arguments\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\n";

fn load(files: &[(&str, &str)]) -> (TestRepo, Workspace) {
    let repo = TestRepo::non_git();
    repo.spec("kcl.mod", KCL_MOD);
    for (path, content) in files {
        repo.write(path, content);
    }
    let workspace = load_workspace(repo.root()).expect("workspace loads with diagnostics");
    (repo, workspace)
}

/// Compile `COMPONENTS` followed by `spec`. The first line of `spec` is `COMPONENTS` + 1.
fn compile(spec: &str) -> (TestRepo, Workspace) {
    load(&[(".ael/system.k", &format!("{COMPONENTS}{spec}"))])
}

/// Schema errors as `(line within spec, message)`.
fn schema_errors(workspace: &Workspace) -> Vec<(u64, String)> {
    let offset = COMPONENTS.lines().count() as u64;
    workspace
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.rule == Rule::SpecSchema && d.severity == Severity::Error)
        .map(|d| {
            let SourceLoc { file, line } = d.loc.clone().expect("schema errors have a location");
            assert_eq!(file.to_str(), Some(".ael/system.k"), "{d:?}");
            (line - offset, d.message.clone())
        })
        .collect()
}

#[test]
fn forbids_accepts_each_rule_kind_and_both_arguments() {
    let (_repo, workspace) = compile(
        r#"ael.Component("ui") { title = "UI", statement = "Renders pages." }
ael.Component("cli") { title = "CLI", statement = "Parses arguments." }
ael.Component("web") { title = "Web", statement = "Serves pages." }
ael.Component("core") {
    title = "Core", statement = "Stores entries.", preserves = [ref.Invariant("layered")]
    satisfies = [ref.Requirement("offline")]
    forbids = [
        ref.Component("api", per = ref.Decision("log_first"))
        ref.Component("ui", per = ref.Invariant("layered"), reason = "Core has no screen.")
        ref.Component("cli", per = ref.Requirement("offline"))
        ref.Component("web")
    ]
}
"#,
    );
    assert!(
        !workspace.graph.has_errors(),
        "{:?}",
        workspace.graph.diagnostics
    );
    let core: EntityKey = "component.core".parse().unwrap();
    let forbids: Vec<_> = workspace.graph.entities[&core]
        .as_component()
        .unwrap()
        .forbids
        .iter()
        .map(|entry| {
            (
                entry.key().to_string(),
                entry.per.as_ref().map(ToString::to_string),
                entry.reason.clone(),
            )
        })
        .collect();
    assert_eq!(
        forbids,
        [
            (
                "component.api".into(),
                Some("decision.log_first".into()),
                None
            ),
            (
                "component.ui".into(),
                Some("invariant.layered".into()),
                Some("Core has no screen.".into())
            ),
            (
                "component.cli".into(),
                Some("requirement.offline".into()),
                None
            ),
            ("component.web".into(), None, None),
        ]
    );
}

#[test]
fn unusable_forbid_forms_fail_at_the_authored_line() {
    for (entry, message) in [
        (
            r#"ael.Forbid(ref.Component("api")) {reason = "Local."}"#,
            "attribute 'Forbid' not found in 'module 'ael''",
        ),
        (
            r#"ref.Component("api", per = [ref.Decision("log_first")])"#,
            "got [DecisionRef]",
        ),
        (
            r#"ref.Component("api", per = ref.Component("core"))"#,
            "got ComponentRef",
        ),
        (
            r#"ref.Component("api", reason = "  ")"#,
            "`reason` on `ref.Component(\"api\")` must be non-empty when set",
        ),
    ] {
        let (_repo, workspace) = compile(&format!(
            "ael.Component(\"core\") {{\n    title = \"Core\", statement = \"Stores entries.\"\n    forbids = [\n        {entry}\n    ]\n}}\n"
        ));
        let errors = schema_errors(&workspace);
        assert!(
            errors
                .iter()
                .any(|(line, text)| *line == 4 && text.contains(message)),
            "{entry}: {errors:#?}"
        );
    }
}

#[test]
fn edge_arguments_outside_forbids_fail_at_the_authored_line() {
    let (_repo, workspace) = compile(
        r#"_shared = ref.Component("api", reason = "Shared.")
_explained = lambda target: str, why: str -> ael.ComponentRef {
    ref.Component(target, reason = why)
}
ael.Component("core") {
    title = "Core", statement = "Stores entries.", preserves = [ref.Invariant("layered")]
    parent = ref.Component("root", per = ref.Decision("log_first"))
    uses = [
        ref.Component(
            "api"
            reason = "Not here."
        )
    ]
    forbids = [_explained("root", "Through a helper.")]
}
ael.Component("root") { title = "Root", statement = "Owns the rest.", uses = [_shared] }
ael.Component("leaf") { title = "Leaf", statement = "Ends the chain.", uses = [_explained("core", "Through a helper.")] }
ael.Operation(ref.Component("core", reason = "Owner."), "write") { title = "Write", statement = "Appends an entry." }
ael.Flow("ingest") {
    title = "Ingest", statement = "Moves entries.", mode = "pipeline"
    steps = [ref.Component("core", reason = "Dropped.").operation("write")]
}
impl.Bind(ref.Component("api", reason = "Bound.")) {code = [impl.Glob("src/**")]}
"#,
    );
    let mut errors = schema_errors(&workspace);
    errors.sort();
    let not_in = |argument: &str, target: &str, field: &str, owner: &str| {
        format!(
            "`{argument}` on `ref.Component(\"{target}\")` is valid only in `Component.forbids`, not in `{field}` of {owner}"
        )
    };
    assert_eq!(
        errors,
        [
            (1, not_in("reason", "api", "uses", "component.root")),
            (3, not_in("reason", "core", "uses", "component.leaf")),
            (7, not_in("per", "root", "parent", "component.core")),
            (11, not_in("reason", "api", "uses", "component.core")),
            (18, not_in("reason", "core", "component", "operation.core::write")),
            (
                21,
                "`reason` describes a component reference in `Component.forbids`; `.operation()` does not carry it over".into()
            ),
            (23, not_in("reason", "api", "target", "impl.Bind")),
        ]
    );

    // Every declaration still compiles, and the accepted entry keeps its reason.
    let core: EntityKey = "component.core".parse().unwrap();
    let forbids = &workspace.graph.entities[&core]
        .as_component()
        .unwrap()
        .forbids;
    assert_eq!(forbids[0].reason.as_deref(), Some("Through a helper."));
    assert_eq!(workspace.graph.entities.len(), 9);
}

#[test]
fn an_edge_argument_in_a_change_fails_at_the_authored_line() {
    let (_repo, workspace) = load(&[
        (".ael/system.k", COMPONENTS),
        (
            ".ael/changes/retire_api.k",
            r#"import ael.change
import ael.ref

change.Change("retire_api") {
    title = "Retire API", statement = "Remove the API.", rationale = "Unused."
    waivers = [change.Waiver {
        rule = "arch/forbidden-dep", reason = "Migrating."
        scope = [ref.Component("api", reason = "Not here.")]
    }]
}
"#,
        ),
    ]);
    let error = workspace
        .graph
        .diagnostics
        .iter()
        .find(|d| d.rule == Rule::SpecSchema)
        .unwrap_or_else(|| panic!("{:?}", workspace.graph.diagnostics));
    let loc = error.loc.as_ref().unwrap();
    assert_eq!(
        (loc.file.to_str(), loc.line),
        (Some(".ael/changes/retire_api.k"), 8),
        "{error:?}"
    );
}

const INTERFACE: &str = r#"ael.Interface("sql") { title = "SQL", statement = "Runs queries.", mechanism = "api" }
"#;

#[test]
fn purpose_outside_uses_fails_at_the_authored_line() {
    let (_repo, workspace) = compile(&format!(
        "{INTERFACE}{}",
        r#"_explained = lambda target: str, why: str -> ael.InterfaceRef {
    ref.Interface(target, purpose = why)
}
ael.Component("core") {
    title = "Core", statement = "Stores entries.", preserves = [ref.Invariant("layered")]
    uses = [_explained("sql", "Accepted."), ref.Component("leaf", purpose = "Accepted.")]
    implements = [
        ref.Interface("sql", purpose = "Not here.")
    ]
    forbids = [
        ref.Component("api", purpose = "Not here either.")
    ]
}
ael.Component("leaf") {
    title = "Leaf", statement = "Ends the chain."
    implements = [_explained("sql", "Through a helper.")]
}
ael.Operation(ref.Component("core"), "write") {
    title = "Write", statement = "Appends an entry."
    exposed_on = ref.Interface("sql", "By position.")
    calls = [ref.Component("leaf", purpose = "Dropped.").operation("read")]
}
ael.Operation(ref.Component("leaf"), "read") { title = "Read", statement = "Reads an entry." }
impl.Bind(ref.Component("core")) { code = [impl.Glob("src/**") {purpose = "Another argument."}] }
"#
    ));
    let mut errors = schema_errors(&workspace);
    errors.sort();
    let not_in = |target: &str, field: &str, owner: &str| {
        format!(
            "`purpose` on `ref.{target}` is valid only in `Component.uses`, not in `{field}` of {owner}"
        )
    };
    assert_eq!(
        errors,
        [
            (
                3,
                not_in("Interface(\"sql\")", "implements", "component.leaf")
            ),
            (
                9,
                not_in("Interface(\"sql\")", "implements", "component.core")
            ),
            (
                12,
                not_in("Component(\"api\")", "forbids", "component.core")
            ),
            (
                21,
                not_in(
                    "Interface(\"sql\")",
                    "exposed_on",
                    "operation.core::write"
                )
            ),
            (
                22,
                "`purpose` describes a component reference in `Component.uses`; `.operation()` does not carry it over".into()
            ),
        ]
    );
}

#[test]
fn unusable_use_forms_fail_at_the_authored_line() {
    for (field, entry, message) in [
        (
            "uses",
            r#"ael.Use(ref.Component("api")) {purpose = "Calls it."}"#,
            "attribute 'Use' not found in 'module 'ael''",
        ),
        (
            "uses",
            r#"ref.Component("api", purpose = "  ")"#,
            "`purpose` on `ref.Component(\"api\")` must be non-empty when set",
        ),
        (
            "uses",
            r#"ref.Interface("sql", purpose = "")"#,
            "`purpose` on `ref.Interface(\"sql\")` must be non-empty when set",
        ),
        (
            "uses",
            r#"ref.Component("api", reason = "Calls it.")"#,
            "`reason` on `ref.Component(\"api\")` is valid only in `Component.forbids`, not in `uses`",
        ),
        (
            "uses",
            r#"ref.Component("api").operation("serve")"#,
            "got [OperationRef]",
        ),
        (
            "uses",
            r#"ref.Component("api").state("sessions")"#,
            "got [StateRef]",
        ),
        ("consumes", r#"ref.Interface("sql")"#, "consumes"),
    ] {
        let (_repo, workspace) = compile(&format!(
            "{INTERFACE}ael.Component(\"core\") {{\n    title = \"Core\", statement = \"Stores entries.\"\n    {field} = [{entry}]\n}}\n"
        ));
        let errors = schema_errors(&workspace);
        assert!(
            errors
                .iter()
                .any(|(line, text)| *line == 4 && text.contains(message)),
            "{entry}: {errors:#?}"
        );
    }
}
