//! `ael.Phase` declarations and `ref.Phase` references of a `State`.

use ael_kcl::load_workspace;
use ael_model::{EntityKey, Rule, SourceLoc, Workspace};
use ael_testkit::TestRepo;

const PREAMBLE: &str = r#"import ael
import ael.ref

ael.Component("store") { title = "Store", statement = "Stores entries." }
ael.Operation(ref.component("store"), "append") { title = "Append", statement = "Appends an entry." }
"#;

const KCL_MOD: &str =
    "[package]\nname = \"phases\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\n";

/// A state whose phases start at line 5 of the declaration.
fn state(phases: &str, transitions: &str) -> String {
    format!(
        r#"ael.State(ref.component("store"), "log") {{
    title = "Log", statement = "Keeps entries in order."
    guarantees = {{ durability = "Survives a crash.", isolation = "Whole entries." }}
    phases = [
        {phases}
    ]
    transitions = [{transitions}]
}}
"#
    )
}

fn transition(from: &str, to: &str) -> String {
    format!(
        "ael.Transition {{ from = {from}, to = {to}, via = [ref.component(\"store\").operation(\"append\")] }}"
    )
}

/// Compile `PREAMBLE` followed by `spec`. The first line of `spec` is `PREAMBLE` + 1.
fn compile(spec: &str) -> Workspace {
    let repo = TestRepo::non_git();
    repo.spec("kcl.mod", KCL_MOD);
    repo.write(".ael/system.k", &format!("{PREAMBLE}{spec}"));
    load_workspace(repo.root()).expect("workspace loads with diagnostics")
}

/// Every diagnostic as `(line within spec, message)`.
fn schema_errors(workspace: &Workspace) -> Vec<(u64, String)> {
    let offset = PREAMBLE.lines().count() as u64;
    workspace
        .graph
        .diagnostics
        .iter()
        .map(|d| {
            assert_eq!(d.rule, Rule::SpecSchema, "{d:?}");
            let SourceLoc { file, line } = d.loc.clone().expect("schema errors have a location");
            assert_eq!(file.to_str(), Some(".ael/system.k"), "{d:?}");
            (line - offset, d.message.clone())
        })
        .collect()
}

#[test]
fn phases_are_typed_and_stay_out_of_the_entity_graph() {
    let workspace = compile(&state(
        r#"ael.Phase("open")
        ael.Phase("sealed") { statement = "Accepts no more entries." }"#,
        &transition(r#"ref.phase("open")"#, r#"ref.phase("sealed")"#),
    ));
    assert_eq!(schema_errors(&workspace), []);
    let key: EntityKey = "state.store::log".parse().unwrap();
    let spec = workspace.graph.entities[&key].as_state().unwrap();
    let phases: Vec<_> = spec
        .phases
        .iter()
        .map(|p| (p.name.as_str(), p.statement.as_deref()))
        .collect();
    assert_eq!(
        phases,
        [("open", None), ("sealed", Some("Accepts no more entries."))]
    );
    assert_eq!(spec.transitions[0].from.name, "open");
    assert_eq!(spec.transitions[0].to.name, "sealed");

    assert_eq!(workspace.graph.entities.len(), 3);
    let mut targets: Vec<_> = workspace
        .graph
        .outgoing(&key)
        .iter()
        .map(|edge| edge.dst.to_string())
        .collect();
    targets.sort();
    assert_eq!(targets, ["component.store", "operation.store::append"]);
}

#[test]
fn invalid_phases_and_references_fail_at_the_authored_line() {
    let two = "ael.Phase(\"open\")\n        ael.Phase(\"sealed\")";
    let open = r#"ref.phase("open")"#;
    let sealed = r#"ref.phase("sealed")"#;
    let valid = transition(open, sealed);
    for (phases, transitions, line, message) in [
        (
            r#""open", "sealed""#,
            valid.clone(),
            4,
            "expected [Phase], got [str(open) | str(sealed)]",
        ),
        (
            two,
            transition(r#""open""#, sealed),
            8,
            "expected PhaseRef, got str(open)",
        ),
        (
            two,
            transition(r#"ael.Phase("open")"#, sealed),
            8,
            "expected PhaseRef, got Phase",
        ),
        (
            two,
            transition(open, r#"ref.phase("seald")"#),
            8,
            "`state.store::log` has a transition to the phase `seald`, which it does not declare. Its phases are `open`, `sealed`",
        ),
        (
            "ael.Phase(\"open\")\n        ael.Phase(\"open\")",
            transition(open, open),
            6,
            "`state.store::log` declares the phase `open` more than once",
        ),
        (
            "ael.Phase(\"open\")\n        ael.Phase(\" \")",
            transition(open, open),
            6,
            "`state.store::log` declares a phase without a name",
        ),
        (
            "ael.Phase(\"open\")\n        ael.Phase(\"sealed\") { statement = \" \" }",
            valid.clone(),
            6,
            "Phase `sealed` has an empty statement",
        ),
        (
            "ael.Phase(\"open\") { title = \"Open\" }\n        ael.Phase(\"sealed\")",
            valid.clone(),
            5,
            "Cannot add member 'title' to schema 'Phase'",
        ),
        (
            "",
            valid.clone(),
            1,
            "States declaring transitions must declare phases",
        ),
    ] {
        let errors = schema_errors(&compile(&state(phases, &transitions)));
        let [(at, text)] = errors.as_slice() else {
            panic!("{phases} / {transitions}: {errors:?}")
        };
        assert_eq!(*at, line, "{text}");
        assert!(text.contains(message), "{text}");
    }
}

#[test]
fn a_phase_reference_is_not_an_entity_reference() {
    let workspace = compile(
        r#"ael.Invariant("sealed_once") { title = "Sealed once", statement = "Logs stay sealed.", category = "safety", scope = [ref.phase("sealed")] }
"#,
    );
    let errors = schema_errors(&workspace);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].1.contains("expected [Ref], got [PhaseRef]"),
        "{errors:?}"
    );
}

#[test]
fn errors_in_shared_and_computed_phases_name_the_line_that_wrote_them() {
    let spec = r#"_phases = [
    ael.Phase("open")
    ael.Phase("open")
]
ael.State(ref.component("store"), "other") {
    title = "Other", statement = "Declares the phase that the log lacks."
    guarantees = { durability = "None.", isolation = "None." }
    phases = [ael.Phase("gone")]
    transitions = [ael.Transition { from = ref.phase("gone"), to = ref.phase("gone"), via = [ref.component("store").operation("append")] }]
}
ael.State(ref.component("store"), "log") {
    title = "Log", statement = "Keeps entries in order."
    guarantees = { durability = "None.", isolation = "None." }
    phases = _phases
    transitions = [
        ael.Transition { from = ref.phase("open"), to = ref.phase("gone"), via = [ref.component("store").operation("append")] }
    ]
}
computed = [ael.State(ref.component("store"), "shard_${n}") {
    title = "Shard", statement = "Keeps a part of the entries."
    guarantees = { durability = "None.", isolation = "None." }
    phases = [ael.Phase("ready")]
    transitions = [
        ael.Transition { from = ref.phase("ready"), to = ref.phase("raedy"), via = [ref.component("store").operation("append")] }
    ]
} for n in ["a"]]
"#;
    let mut errors = schema_errors(&compile(spec));
    errors.sort();
    let lines: Vec<_> = errors.iter().map(|(line, _)| *line).collect();
    assert_eq!(lines, [3, 16, 24], "{errors:?}");
}
