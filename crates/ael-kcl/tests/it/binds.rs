//! `Entity.binds`: which fields each kind of entity accepts, one `Bind` per pack, and the lines
//! that diagnostics point to.

use ael_kcl::load_workspace;
use ael_model::{
    CodeRef, Diagnostic, EntityKey, FileRef, GlobRef, Rule, Severity, SymbolRef, VerifierRef,
    Workspace,
};
use ael_testkit::TestRepo;

const IMPORTS: &str =
    "import ael\nimport ael.impl\nimport ael.ref\nimport packs.security as security\n";

fn load(files: &[(&str, &str)], security: bool) -> Workspace {
    let repo = TestRepo::non_git();
    let packs: &[&str] = if security { &["security"] } else { &[] };
    repo.with_kcl_mod("binds", packs);
    for (path, content) in files {
        repo.spec(path, content);
    }
    load_workspace(repo.root()).expect("workspace loads with diagnostics")
}

/// Compile `spec` after `IMPORTS`, so that its first line is line 5 of `system.k`.
fn compile(spec: &str) -> Workspace {
    load(&[("system.k", &format!("{IMPORTS}{spec}"))], true)
}

fn errors(workspace: &Workspace) -> Vec<&Diagnostic> {
    let mut errors: Vec<_> = workspace
        .graph
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    errors.sort_by_key(|d| d.loc.as_ref().map(|loc| loc.line));
    errors
}

fn line(diagnostic: &Diagnostic) -> u64 {
    let loc = diagnostic.loc.as_ref().expect("located diagnostic");
    assert_eq!(loc.file.to_str(), Some(".ael/system.k"), "{diagnostic:?}");
    loc.line
}

fn key(key: &str) -> EntityKey {
    key.parse().unwrap()
}

/// One entity of every kind, each a declaration that `binds` completes.
const KINDS: [(&str, &str); 11] = [
    (
        "component.core",
        r#"ael.Component("core") {title = "Core", statement = "Runs jobs.", preserves = [ref.Invariant("once")]"#,
    ),
    (
        "extern.kernel",
        r#"ael.Extern("kernel") {title = "Kernel", statement = "Schedules threads.""#,
    ),
    (
        "interface.http",
        r#"ael.Interface("http") {mechanism = "api", title = "HTTP", statement = "Accepts requests.""#,
    ),
    (
        "state.jobs",
        r#"ael.State("jobs") {owner = ref.Component("core"), title = "Jobs", statement = "Holds jobs.", guarantees = {durability = "None.", isolation = "None."}"#,
    ),
    (
        "operation.run",
        r#"ael.Operation("run") {owner = ref.Component("core"), title = "Run", statement = "Runs one job.""#,
    ),
    (
        "flow.drain",
        r#"ael.Flow("drain") {title = "Drain", statement = "Empties the queue.", steps = [ael.Step {run = ref.Operation("run")}]"#,
    ),
    (
        "requirement.fast",
        r#"ael.Requirement("fast") {title = "Fast", statement = "Jobs start at once.""#,
    ),
    (
        "invariant.once",
        r#"ael.Invariant("once") {title = "Once", statement = "A job runs once.", scope = [ref.Component("core")]"#,
    ),
    (
        "decision.queue",
        r#"ael.Decision("queue") {title = "Queue", statement = "Keep jobs in a queue.", rationale = "Bursts wait.", affects = [ref.Component("core")]"#,
    ),
    (
        "tradeoff.memory",
        r#"ael.Tradeoff("memory") {title = "Memory", statement = "A longer queue uses more memory.", rationale = "Memory is cheap.", sides = [ael.TradeoffSide {item = ref.Requirement("fast"), direction = "improves", explanation = "Bursts wait."}, ael.TradeoffSide {item = ref.Invariant("once"), direction = "degrades", explanation = "More to replay."}]"#,
    ),
    (
        "assumption.clock",
        r#"ael.Assumption("clock") {title = "Clock", statement = "The clock never goes back.", if_broken = "Jobs start late.""#,
    ),
];

/// Compile all of `KINDS`, one per line, each with `binds = [{bind}]`.
fn compile_kinds(bind: impl Fn(&str) -> String) -> Workspace {
    let spec: String = KINDS
        .iter()
        .map(|(id, head)| format!("{head}, binds = [{}]}}\n", bind(id)))
        .collect();
    compile(&spec)
}

#[test]
fn each_bind_field_is_limited_to_the_kinds_it_describes() {
    let gap = r#"gaps = [impl.Gap {reason = "No stress test."}]"#;
    for (schema, field, value, kinds, accepted) in [
        (
            "impl.Bind",
            "code",
            r#"code = [impl.Symbol("x")]"#,
            "a component, extern, interface, state, operation or flow",
            &[
                "component",
                "extern",
                "interface",
                "state",
                "operation",
                "flow",
            ][..],
        ),
        (
            "impl.Bind",
            "gaps",
            gap,
            "a requirement, invariant or operation",
            &["requirement", "invariant", "operation"][..],
        ),
        (
            "security.Bind",
            "privilege",
            r#"privilege = "privileged""#,
            "a component or extern",
            &["component", "extern"][..],
        ),
        (
            "security.Bind",
            "integrity",
            r#"integrity = "validated""#,
            "an interface or state",
            &["interface", "state"][..],
        ),
        (
            "security.Bind",
            "confidentiality",
            r#"confidentiality = "secret""#,
            "an interface or state",
            &["interface", "state"][..],
        ),
        (
            "security.Bind",
            "sanitizes",
            r#"sanitizes = [ref.Invariant("once")]"#,
            "an operation",
            &["operation"][..],
        ),
    ] {
        let workspace = compile_kinds(|id| match (field, id) {
            // An extern takes packages only.
            ("code", "extern.kernel") => r#"impl.Bind {code = [impl.Package("linux")]}"#.to_owned(),
            _ => format!("{schema} {{{value}}}"),
        });
        let expected: Vec<_> = (5..)
            .zip(KINDS)
            .filter(|(_, (id, _))| !accepted.contains(&id.split('.').next().unwrap()))
            .map(|(line, (id, _))| {
                (
                    line,
                    id.to_owned(),
                    format!("`{field}` in `{schema}` is valid only on {kinds}, not on {id}"),
                )
            })
            .collect();
        let found = errors(&workspace);
        let actual: Vec<_> = found
            .iter()
            .map(|d| {
                let entity = d.entity.as_ref().expect("names the entity").to_string();
                (line(d), entity, d.message.clone())
            })
            .collect();
        assert_eq!(actual, expected, "{schema}.{field}");
        for error in found {
            assert_eq!(error.rule, Rule::SpecInvalidBind);
        }
        // The entity itself compiles, and only a valid field reaches the graph.
        assert_eq!(workspace.graph.entities.len(), KINDS.len());
    }
    assert!(!Rule::SpecInvalidBind.is_waivable());
}

#[test]
fn an_empty_code_list_is_valid_everywhere_and_an_empty_gaps_list_is_not() {
    let with = |field: &str| {
        compile_kinds(|_| format!(r#"impl.Bind {{verifiers = [impl.File("proof.txt")], {field}}}"#))
    };
    assert_eq!(errors(&with("code = []")), Vec::<&Diagnostic>::new());
    for field in ["gaps = []", "gaps = None"] {
        assert_eq!(errors(&with(field)).len(), KINDS.len() - 3, "{field}");
    }
}

#[test]
fn a_misplaced_field_is_reported_at_its_bind_and_the_rest_still_binds() {
    let workspace = compile(
        r#"ael.Component("core") {
    title = "Core"
    statement = "Runs jobs."
    binds = [
        security.Bind {privilege = "privileged"}
        impl.Bind {
            code = [impl.Glob("src/**")]
            gaps = [impl.Gap {reason = "No stress test."}]
        }
    ]
}
"#,
    );
    let found = errors(&workspace);
    let [error] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!((error.rule, line(error)), (Rule::SpecInvalidBind, 10));
    assert_eq!(
        workspace.graph.owned_globs(&key("component.core")),
        ["src/**"]
    );
}

#[test]
fn a_second_bind_of_one_pack_is_an_error_at_its_line() {
    let workspace = compile(
        r#"_wal = impl.Bind {code = [impl.Glob("wal/**")]}
ael.Component("core") {
    title = "Core"
    statement = "Runs jobs."
    binds = [
        impl.Bind {code = [impl.Glob("src/**")]}
        security.Bind {privilege = "privileged"}
        impl.Bind {
            code = [impl.Glob("lib/**")]
        }
        security.Bind {privilege = "privileged"}
    ]
}
ael.Component("log") {
    title = "Log", statement = "Keeps entries."
    binds = [_wal]
}
"#,
    );
    let found: Vec<_> = errors(&workspace)
        .into_iter()
        .map(|d| (d.rule, line(d), d.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (
                Rule::SpecInvalidBind,
                12,
                "component.core has more than one `impl.Bind`. Write one, with every entry in it."
            ),
            (
                Rule::SpecInvalidBind,
                15,
                "component.core has more than one `security.Bind`. Write one, with every entry in it."
            ),
        ]
    );
    let graph = &workspace.graph;
    assert_eq!(graph.owned_globs(&key("component.core")), ["src/**"]);
    assert_eq!(graph.owned_globs(&key("component.log")), ["wal/**"]);
}

#[test]
fn anchors_and_binds_keep_their_authored_lines() {
    let workspace = compile(
        r#"_core = ref.Component("core")
_fast = True
ael.Component("core") {
    title = "Core"
    statement = "Runs jobs."
    binds = [
        security.Bind {privilege = "privileged"}
        impl.Bind {
            code = [
                impl.Glob("src/**")
                impl.File("build.rs") {
                    purpose = "Generates tables."
                }
            ]
            if _fast:
                verifiers = [
                    impl.Symbol("tests::runs")
                ]
        }
    ]
}
ael.Operation("run") {
    owner = _core
    title = "Run", statement = "Runs one job."
    binds = [impl.Bind {code = [impl.Symbol("run")]}]
}
"#,
    );
    assert_eq!(errors(&workspace), Vec::<&Diagnostic>::new());
    let graph = &workspace.graph;
    let core = key("component.core");
    let of = |loc: Option<ael_model::SourceLoc>| loc.expect("located").line;
    let glob = CodeRef::Glob(GlobRef::new("src/**"));
    let file = CodeRef::File(FileRef::new("build.rs"));
    let test = VerifierRef::Symbol(SymbolRef::new("tests::runs"));
    assert_eq!(of(graph.code_loc(&core, &glob)), 14);
    assert_eq!(of(graph.code_loc(&core, &file)), 15);
    assert_eq!(of(graph.verifier_loc(&core, &test)), 21);
    assert_eq!(graph.impl_bindings[&core].locs[0].line, 12);
    assert_eq!(graph.entities[&core].loc.as_ref().unwrap().line, 7);

    let run = key("operation.run");
    let symbol = CodeRef::Symbol(SymbolRef::new("run"));
    assert_eq!(of(graph.code_loc(&run, &symbol)), 29);
    // An anchor without a site of its own falls back to the `Bind`.
    let unwritten = CodeRef::Symbol(SymbolRef::new("other"));
    assert_eq!(of(graph.code_loc(&core, &unwritten)), 12);
}

#[test]
fn graph_errors_about_an_anchor_point_to_it() {
    let workspace = compile(
        r#"ael.Extern("kernel") {
    title = "Kernel", statement = "Schedules threads."
    binds = [
        impl.Bind {
            code = [
                impl.Package("linux")
                impl.Glob("src/**")
            ]
        }
    ]
}
"#,
    );
    let found = errors(&workspace);
    let [error] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!((error.rule, line(error)), (Rule::SpecInvalidBind, 11));
    assert!(error.message.contains("`glob` is not valid"), "{error:?}");
}

#[test]
fn a_bind_outside_an_entity_fails_at_its_line() {
    const CORE: &str = r#"ael.Component("core") {title = "Core", statement = "Runs jobs."}"#;
    for (block, line_in_spec, message) in [
        (
            r#"impl.Bind(ref.Component("core")) {code = [impl.Glob("src/**")]}"#,
            2,
            "`impl.Bind` stands outside an entity, so it binds nothing. Move it into component.core: `binds = [impl.Bind {...}]`",
        ),
        (
            r#"impl.Bind(ref.Extern("kernel")) {code = [impl.Package("linux")]}"#,
            2,
            "Move it into extern.kernel: `binds = [impl.Bind {...}]`",
        ),
        (
            r#"impl.Bind {code = [impl.Glob("src/**")]}"#,
            2,
            "`impl.Bind` stands outside an entity, so it binds nothing. Move it into the entity it describes: `binds = [impl.Bind {...}]`",
        ),
        (
            "[\n    security.Bind {privilege = \"internal\"}\n]",
            3,
            "`security.Bind` stands outside an entity, so it binds nothing. Move it into the entity it describes: `binds = [security.Bind {...}]`",
        ),
        (
            r#"security.Label(ref.Component("core")) {privilege = "internal"}"#,
            2,
            "attribute 'Label' not found",
        ),
        (
            r#"_bind = impl.Bind(ref.Component("core")) {code = [impl.Glob("src/**")]}"#,
            2,
            "takes 0 positional argument but 1 were given",
        ),
    ] {
        let workspace = compile(&format!("{CORE}\n{block}\n"));
        let found = errors(&workspace);
        let error = found
            .iter()
            .find(|d| d.message.contains(message))
            .unwrap_or_else(|| panic!("{block}: {found:?}"));
        assert_eq!(error.rule, Rule::SpecSchema, "{block}");
        assert_eq!(line(error), 4 + line_in_spec, "{block}");
    }
}

#[test]
fn removed_target_fixed_pack_and_core_bind_are_rejected() {
    for (bind, rule, message) in [
        (
            r#"impl.Bind {target = ref.Component("core"), code = []}"#,
            Rule::SpecSchema,
            "Cannot add member 'target' to schema 'Bind'",
        ),
        (
            r#"impl.Bind {pack = "security"}"#,
            Rule::SpecSchema,
            "expected str(impl), got str(security)",
        ),
        (
            "ael.Bind {}",
            Rule::SpecInvalidBind,
            "`binds` of component.core has an entry that belongs to no pack. Write the `Bind` of a pack, such as `impl.Bind`",
        ),
    ] {
        let workspace = compile(&format!(
            "ael.Component(\"core\") {{\n    title = \"Core\", statement = \"Runs jobs.\"\n    binds = [\n        {bind}\n    ]\n}}\n"
        ));
        let found = errors(&workspace);
        let error = found
            .iter()
            .find(|d| d.message.contains(message))
            .unwrap_or_else(|| panic!("{bind}: {found:?}"));
        assert_eq!((error.rule, line(error)), (rule, 8), "{bind}");
    }
}

#[test]
fn security_bind_without_its_pack_names_the_setting_that_enables_it() {
    let spec = format!(
        "{IMPORTS}{}",
        r#"ael.Component("core") {
    title = "Core", statement = "Runs jobs."
    binds = [security.Bind {privilege = "privileged"}]
}
"#
    );
    let workspace = load(&[("system.k", &spec)], false);
    let found = errors(&workspace);
    let [error] = found.as_slice() else {
        panic!("{found:?}");
    };
    assert_eq!((error.rule, line(error)), (Rule::SpecSchema, 4));
    assert_eq!(
        error.message,
        "the `security` pack is not enabled. Add it to `packs` under `[ael]` in `.ael/kcl.mod`: `packs = [\"security\"]`"
    );
}

#[test]
fn an_extension_and_an_extern_take_binds_and_no_entity_repeats_them() {
    let workspace = load(
        &[
            (
                "ext/worker.k",
                "import ael\n\nschema Worker[name: str](ael.Component):\n    id = name\n    queue: str\n",
            ),
            (
                "system.k",
                r#"import ael
import ael.impl
import ext

ext.Worker("mailer") {
    title = "Mailer", statement = "Sends mail."
    queue = "mail"
    binds = [impl.Bind {code = [impl.Glob("src/mailer/**")]}]
}
ael.Extern("smtp") {
    title = "SMTP", statement = "Relays mail."
    binds = [impl.Bind {code = [impl.Package("lettre")]}]
}
"#,
            ),
        ],
        false,
    );
    assert_eq!(errors(&workspace), Vec::<&Diagnostic>::new());
    let graph = &workspace.graph;
    assert_eq!(
        graph.owned_globs(&key("component.mailer")),
        ["src/mailer/**"]
    );
    assert_eq!(graph.packages(&key("extern.smtp"))[0].name, "lettre");
    for entity in graph.entities.values() {
        let json = serde_json::to_value(entity).unwrap().to_string();
        assert!(!json.contains("\"binds\""), "{json}");
        assert!(
            !json.contains("src/mailer") && !json.contains("lettre"),
            "{json}"
        );
    }
}

#[test]
fn detached_binds_in_if_unbraced_calls_and_core_bind_are_reported() {
    crate::check(
        r#"
            //- .ael/kcl.mod
            [package]
            name = "fixture"
            edition = "v0.11.2"
            version = "0.0.1"

            [dependencies]
            ael = { path = ".gen/ael" }
            packs = { path = ".gen/packs" }

            [ael]
            packs = ["security"]

            [profile]
            entries = []

            //- .ael/system.k
            import ael
            import ael.impl
            import ael.ref
            import packs.security
            ael.Component("core") { title = "Core", statement = "Runs." }
            if True:
                impl.Bind(ref.Component("core")) # error: spec/schema component.core
            else:
                security.Bind() # error: spec/schema `security.Bind` stands outside
            ael.Bind {} # error: spec/schema `ael.Bind` stands outside
        "#,
    );
}

#[test]
fn duplicate_impl_bind_does_not_pollute_anchor_locs() {
    let workspace = compile(
        "ael.Component(\"core\") {\n    title = \"Core\", statement = \"Runs.\"\n    binds = [\n        \
         impl.Bind {\n            code = [impl.Glob(\"src/**\")]\n        }\n        \
         impl.Bind {\n            code = [impl.Glob(\"src/**\"), impl.Glob(\"lib/**\")]\n        }\n    ]\n}\n",
    );
    let loc = |g| {
        workspace
            .graph
            .code_loc(&key("component.core"), &CodeRef::Glob(GlobRef::new(g)))
            .unwrap()
            .line
    };
    assert_eq!((loc("src/**"), loc("lib/**")), (9, 8));
}

#[test]
fn unused_top_level_bind_variables_fail_at_their_line() {
    let workspace = compile(
        r#"ael.Component("core") { title = "Core", statement = "Runs." }
_orphan_impl = impl.Bind { code = [impl.Glob("src/**")] }
orphan_public = security.Bind { privilege = "privileged" }
_orphan_core = ael.Bind {}
_orphan_unif: impl.Bind { code = [impl.Glob("lib/**")] }
_dead_leaf = impl.Bind { code = [impl.Glob("dead/**")] }
_dead_list = [_dead_leaf]
_shadowed = impl.Bind { code = [impl.Glob("shadow/**")] }
_items = [ael.Component(_shadowed) { title = "S", statement = "S." } for _shadowed in ["a"]]
code = impl.Bind { code = [impl.Glob("key/**")] }
ael.Component("other") {
    title = "Other", statement = "Also runs."
    binds = [impl.Bind { code = [impl.Glob("other/**")] }]
}
"#,
    );
    let found: Vec<_> = errors(&workspace)
        .into_iter()
        .map(|d| (d.rule, line(d), d.message.clone()))
        .collect();
    assert_eq!(
        found,
        [
            (
                Rule::SpecInvalidBind,
                6,
                "top-level variable `_orphan_impl` defines `impl.Bind`, which no entity lists in `binds`; attach it in an entity's `binds = [...]` or remove it".to_owned(),
            ),
            (
                Rule::SpecInvalidBind,
                7,
                "top-level variable `orphan_public` defines `security.Bind`, which no entity lists in `binds`; attach it in an entity's `binds = [...]` or remove it".to_owned(),
            ),
            (
                Rule::SpecInvalidBind,
                8,
                "top-level variable `_orphan_core` defines `ael.Bind`, which no entity lists in `binds`; move a pack's `Bind`, such as `impl.Bind`, into an entity's `binds = [...]` or remove it".to_owned(),
            ),
            (
                Rule::SpecInvalidBind,
                9,
                "top-level variable `_orphan_unif` defines `impl.Bind`, which no entity lists in `binds`; attach it in an entity's `binds = [...]` or remove it".to_owned(),
            ),
            (
                Rule::SpecInvalidBind,
                10,
                "top-level variable `_dead_leaf` defines `impl.Bind`, which no entity lists in `binds`; attach it in an entity's `binds = [...]` or remove it".to_owned(),
            ),
            (
                Rule::SpecInvalidBind,
                12,
                "top-level variable `_shadowed` defines `impl.Bind`, which no entity lists in `binds`; attach it in an entity's `binds = [...]` or remove it".to_owned(),
            ),
            (
                Rule::SpecInvalidBind,
                14,
                "top-level variable `code` defines `impl.Bind`, which no entity lists in `binds`; attach it in an entity's `binds = [...]` or remove it".to_owned(),
            ),
        ]
    );
}

#[test]
fn used_top_level_bind_variables_pass_across_files_helpers_and_ext() {
    let workspace = load(
        &[
            (
                "ext/helpers.k",
                r#"import ael
import ael.impl
exported_bind = impl.Bind { verifiers = [impl.File("proof.txt")] }
_exported_base = impl.Bind { verifiers = [impl.File("base.txt")] }
exported_list = [_exported_base]
make_comp = lambda id: str, binds: [ael.Bind] -> ael.Component {
    ael.Component(id) { title = id, statement = "Built via helper.", binds = binds }
}
"#,
            ),
            (
                "common.k",
                r#"import ael.impl
shared_public = impl.Bind { code = [impl.Glob("shared/**")] }
_private_collision = impl.Bind { code = [impl.Glob("unused/**")] }
"#,
            ),
            (
                "system.k",
                r#"import ael
import ael.impl
import ext

_direct = impl.Bind { code = [impl.Glob("direct/**")] }
_trans_leaf = impl.Bind { code = [impl.Glob("trans/**")] }
_trans_list = [_trans_leaf]
_trans_cfg = { binds = _trans_list }
_local_fn_bind = impl.Bind { code = [impl.Glob("localfn/**")] }
_ext_fn_bind = impl.Bind { code = [impl.Glob("extfn/**")] }
_private_collision = impl.Bind { code = [impl.Glob("used/**")] }

_mk = lambda id: str, b: ael.Bind -> ael.Component {
    ael.Component(id) { title = id, statement = "Built locally.", binds = [b] }
}

ael.Component("c_direct") { title = "Direct", statement = "Runs.", binds = [_direct] }
ael.Component("c_trans") { title = "Trans", statement = "Runs.", **_trans_cfg }
ael.Component("c_shared") { title = "Shared", statement = "Runs.", binds = [shared_public] }
ael.Component("c_private") { title = "Priv", statement = "Runs.", binds = [_private_collision] }
_c_local = _mk("c_local", _local_fn_bind)
_c_ext = ext.make_comp("c_ext", [_ext_fn_bind])
"#,
            ),
        ],
        false,
    );
    let found = errors(&workspace);
    let [only] = found.as_slice() else {
        panic!("expected only common.k's unused _private_collision, got {found:#?}");
    };
    assert_eq!(only.rule, Rule::SpecInvalidBind);
    assert_eq!(
        only.loc
            .as_ref()
            .map(|l| (l.file.to_str().unwrap(), l.line)),
        Some((".ael/common.k", 3))
    );
    assert!(only.message.contains("`_private_collision`"), "{only:?}");
}
