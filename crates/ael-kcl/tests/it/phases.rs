//! `ael.Phase` declarations and `ref.Phase` references of a `State`.

use ael_kcl::load_workspace;
use ael_model::{EntityKey, Rule, SourceLoc, Workspace};
use ael_testkit::TestRepo;

const PREAMBLE: &str = r#"import ael
import ael.ref

ael.Component("store") { title = "Store", statement = "Stores entries." }
ael.Operation("append") { owner = ref.Component("store"), title = "Append", statement = "Appends an entry.", writes = [WRITES] }
"#;

const KCL_MOD: &str =
    "[package]\nname = \"phases\"\n\n[dependencies]\nael = { path = \".gen/ael\" }\n";

/// A state whose phases start at line 6 of the declaration.
fn state(phases: &str, transitions: &str) -> String {
    format!(
        r#"ael.State("log") {{
    owner = ref.Component("store")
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
    format!("ael.Transition {{ from = {from}, to = {to}, via = [ref.Operation(\"append\")] }}")
}

/// Compile `PREAMBLE`, whose operation writes `states`, followed by `spec`.
/// The first line of `spec` is `PREAMBLE` + 1.
fn compile(states: &[&str], spec: &str) -> Workspace {
    let writes: Vec<_> = states
        .iter()
        .map(|state| format!("ref.State(\"{state}\")"))
        .collect();
    let preamble = PREAMBLE.replace("WRITES", &writes.join(", "));
    let repo = TestRepo::non_git();
    repo.spec("kcl.mod", KCL_MOD);
    repo.write(".ael/system.k", &format!("{preamble}{spec}"));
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
    let workspace = compile(
        &["log"],
        &state(
            r#"ael.Phase("open")
        ael.Phase("sealed") { statement = "Accepts no more entries." }"#,
            &transition(r#"ref.Phase("open")"#, r#"ref.Phase("sealed")"#),
        ),
    );
    assert_eq!(schema_errors(&workspace), []);
    let key: EntityKey = "state.log".parse().unwrap();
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
    assert_eq!(targets, ["component.store", "operation.append"]);
}

#[test]
fn invalid_phases_and_references_fail_at_the_authored_line() {
    let two = "ael.Phase(\"open\")\n        ael.Phase(\"sealed\")";
    let open = r#"ref.Phase("open")"#;
    let sealed = r#"ref.Phase("sealed")"#;
    let valid = transition(open, sealed);
    for (phases, transitions, line, message) in [
        (
            r#""open", "sealed""#,
            valid.clone(),
            5,
            "expected [Phase], got [str(open) | str(sealed)]",
        ),
        (
            two,
            transition(r#""open""#, sealed),
            9,
            "expected PhaseRef, got str(open)",
        ),
        (
            two,
            transition(r#"ael.Phase("open")"#, sealed),
            9,
            "expected PhaseRef, got Phase",
        ),
        (
            two,
            transition(open, r#"ref.Phase("seald")"#),
            9,
            "`state.log` has a transition to the phase `seald`, which it does not declare. Its phases are `open`, `sealed`",
        ),
        (
            "ael.Phase(\"open\")\n        ael.Phase(\"open\")",
            transition(open, open),
            7,
            "`state.log` declares the phase `open` more than once",
        ),
        (
            "ael.Phase(\"open\")\n        ael.Phase(\" \")",
            transition(open, open),
            7,
            "`state.log` declares a phase without a name",
        ),
        (
            "ael.Phase(\"open\")\n        ael.Phase(\"sealed\") { statement = \" \" }",
            valid.clone(),
            7,
            "Phase `sealed` has an empty statement",
        ),
        (
            "ael.Phase(\"open\") { title = \"Open\" }\n        ael.Phase(\"sealed\")",
            valid.clone(),
            6,
            "Cannot add member 'title' to schema 'Phase'",
        ),
        (
            "",
            valid.clone(),
            1,
            "States declaring transitions must declare phases",
        ),
    ] {
        let errors = schema_errors(&compile(&["log"], &state(phases, &transitions)));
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
        &[],
        r#"ael.Invariant("sealed_once") { title = "Sealed once", statement = "Logs stay sealed.", category = "safety", scope = [ref.Phase("sealed")] }
"#,
    );
    let errors = schema_errors(&workspace);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].1.contains(
            "expected [ComponentRef | ExternRef | InterfaceRef | StateRef | OperationRef | FlowRef], got [PhaseRef]"
        ),
        "{errors:?}"
    );
}

#[test]
fn errors_in_shared_and_computed_phases_name_the_line_that_wrote_them() {
    let spec = r#"_phases = [
    ael.Phase("open")
    ael.Phase("open")
]
ael.State("other") {
    owner = ref.Component("store")
    title = "Other", statement = "Declares the phase that the log lacks."
    guarantees = { durability = "None.", isolation = "None." }
    phases = [ael.Phase("gone")]
    transitions = [ael.Transition { from = ref.Phase("gone"), to = ref.Phase("gone"), via = [ref.Operation("append")] }]
}
ael.State("log") {
    owner = ref.Component("store")
    title = "Log", statement = "Keeps entries in order."
    guarantees = { durability = "None.", isolation = "None." }
    phases = _phases
    transitions = [
        ael.Transition { from = ref.Phase("open"), to = ref.Phase("gone"), via = [ref.Operation("append")] }
    ]
}
computed = [ael.State("shard_${n}") {
    owner = ref.Component("store")
    title = "Shard", statement = "Keeps a part of the entries."
    guarantees = { durability = "None.", isolation = "None." }
    phases = [ael.Phase("ready")]
    transitions = [
        ael.Transition { from = ref.Phase("ready"), to = ref.Phase("raedy"), via = [ref.Operation("append")] }
    ]
} for n in ["a"]]
"#;
    let mut errors = schema_errors(&compile(&["other", "log", "shard_a"], spec));
    errors.sort();
    let lines: Vec<_> = errors.iter().map(|(line, _)| *line).collect();
    assert_eq!(lines, [3, 18, 27], "{errors:?}");
}

#[test]
fn repeated_undeclared_phase_references_point_to_their_own_lines() {
    let spec = r#"ael.State("log") {
    owner = ref.Component("store")
    title = "Log", statement = "Keeps entries in order."
    guarantees = { durability = "None.", isolation = "None." }
    phases = [
        ael.Phase(_name = "open")
        ael.Phase(_name = "open")
    ]
    transitions = [
        ael.Transition { from = ref.Phase(name = "open"), to = ref.Phase(name = "ghost"), via = [ref.Operation("append")] }
        ael.Transition { from = ref.Phase(name = "ghost"), to = ref.Phase(name = "open"), via = [ref.Operation("append")] }
    ]
}
"#;
    let mut errors = schema_errors(&compile(&["log"], spec));
    errors.sort();
    let lines: Vec<_> = errors.iter().map(|(line, _)| *line).collect();
    assert_eq!(lines, [7, 10, 11], "{errors:?}");
}

#[test]
fn computed_state_does_not_steal_phase_locations_from_discovered_states() {
    let spec = r#"ael.State("other") {
    owner = ref.Component("store")
    title = "Other", statement = "Has a valid transition using `raedy`."
    guarantees = { durability = "None.", isolation = "None." }
    phases = [ael.Phase("raedy")]
    transitions = [ael.Transition { from = ref.Phase("raedy"), to = ref.Phase("raedy"), via = [ref.Operation("append")] }]
}
computed = [ael.State("shard_${n}") {
    owner = ref.Component("store")
    title = "Shard", statement = "Keeps a part of the entries."
    guarantees = { durability = "None.", isolation = "None." }
    phases = [ael.Phase("ready")]
    transitions = [
        ael.Transition { from = ref.Phase("ready"), to = ref.Phase("raedy"), via = [ref.Operation("append")] }
    ]
} for n in ["a"]]
"#;
    let errors = schema_errors(&compile(&["other", "shard_a"], spec));
    let lines: Vec<_> = errors.iter().map(|(line, _)| *line).collect();
    assert_eq!(lines, [14], "{errors:?}");
}
